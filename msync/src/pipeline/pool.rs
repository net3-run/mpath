use std::{
  cell::Cell,
  collections::VecDeque,
  thread::{self, JoinHandle, available_parallelism},
};

use autozstd::Level;
use ihash::{HashMap, HashMapExt, HashSet};
use qio::{
  PlatPlatform,
  chan::{AsyncRx, AsyncTx, MTx, mpsc, spsc},
  topo::{CpuInfo, Platform, Topology, pin_current},
};

use crate::{
  Error, Result,
  chunk::SMALL_FILE_MAX,
  pipeline::{ComputeOutput, ComputeTask, JOB_QUEUE_CAP, worker::execute_task},
  slab::Compressor,
};

/// Bounded capacity per dedicated Core 0 -> worker SPSC ring.
const PER_WORKER_CAP: usize = 64;

/// Initial throughput assumption (16 MiB/s) so `autozstd` avoids ultra-slow levels
/// before sufficient wire bytes establish the true path speed.
const DEFAULT_NET_SPEED_BPS: u64 = 16 * 1024 * 1024;
/// Floor throughput fed to `autozstd::Adaptive` so idle pauses or slow-start
/// never drop into `Level::Best` (Level 19) CPU stalls.
const MIN_NET_SPEED_BPS: u64 = 4 * 1024 * 1024;

type DoneTx = MTx<mpsc::Ring<(usize, ComputeOutput)>>;
type DoneRx = AsyncRx<mpsc::Ring<(usize, ComputeOutput)>>;

struct WorkerJob {
  speed_bps: u64,
  fast_only: bool,
  task: ComputeTask,
}

struct WorkerSlot {
  tx: Option<AsyncTx<spsc::Ring<WorkerJob>>>,
  in_flight: Cell<usize>,
  handle: Option<JoinHandle<()>>,
}

/// CPU-pinned compute pool connected to Core 0 via per-worker lock-free `qio`
/// SPSC queues and a single MPSC completion queue (zero atomics).
pub struct ComputePool {
  worker_li: Vec<WorkerSlot>,
  done_rx: Option<DoneRx>,
  pending: HashMap<u64, ComputeOutput>,
  pending_order: VecDeque<u64>,
  net_speed_bps: Cell<u64>,
  total_in_flight: Cell<usize>,
  next_job_id: u64,
}

impl ComputePool {
  /// Spawns `worker_cnt` OS threads pinned to `core_li[1..]` (graceful 1-core
  /// fallback when fewer than 2 cores are available).
  pub fn new(pin_cpu: bool, worker_cnt: usize, fixed_level: Option<Level>) -> Result<Self> {
    Self::with_policy(pin_cpu, worker_cnt, fixed_level, false)
  }

  /// Spawns `worker_cnt` OS threads with an explicit `compress_disabled` flag.
  pub fn with_policy(
    pin_cpu: bool,
    worker_cnt: usize,
    fixed_level: Option<Level>,
    compress_disabled: bool,
  ) -> Result<Self> {
    let cpu_li: Vec<CpuInfo> = PlatPlatform::probe_topo()
      .map(|topo| topo.allowed_cpu_li().to_vec())
      .unwrap_or_default();
    let count = if worker_cnt == 0 {
      let detected = if cpu_li.is_empty() {
        available_parallelism().map(usize::from).unwrap_or(1)
      } else {
        cpu_li.len()
      };
      detected.saturating_sub(1).max(1)
    } else {
      worker_cnt.max(1)
    };

    let done_cap = JOB_QUEUE_CAP.max(count.saturating_mul(PER_WORKER_CAP));
    let (done_tx, done_rx): (DoneTx, DoneRx) = mpsc::bounded_block_async(done_cap);

    let mut worker_li = Vec::with_capacity(count);
    for idx in 0..count {
      let (tx, rx) = spsc::bounded_async_block::<WorkerJob>(PER_WORKER_CAP);
      let done = done_tx.clone();
      let pin_core = if pin_cpu && cpu_li.len() > 1 {
        Some(cpu_li[1 + (idx % (cpu_li.len() - 1))])
      } else {
        None
      };
      let handle = thread::Builder::new()
        .name(format!("msync-w{idx}"))
        .spawn(move || {
          if let Some(cpu) = &pin_core {
            let _ = pin_current(cpu);
          }
          let mut compressor = Compressor::with_policy(fixed_level, compress_disabled);
          let mut small_buf = Vec::with_capacity(SMALL_FILE_MAX);
          let mut chunk_buf = Vec::new();
          while let Ok(job) = rx.recv() {
            let output = execute_task(
              job.task,
              &mut compressor,
              &mut small_buf,
              &mut chunk_buf,
              job.speed_bps,
              job.fast_only,
            );
            if done.send((idx, output)).is_err() {
              break;
            }
          }
        })?;
      worker_li.push(WorkerSlot {
        tx: Some(tx),
        in_flight: Cell::new(0),
        handle: Some(handle),
      });
    }

    Ok(Self {
      worker_li,
      done_rx: Some(done_rx),
      pending: HashMap::with_capacity(done_cap.min(256)),
      pending_order: VecDeque::with_capacity(done_cap.min(256)),
      net_speed_bps: Cell::new(DEFAULT_NET_SPEED_BPS),
      total_in_flight: Cell::new(0),
      next_job_id: 1,
    })
  }

  /// Current queued + executing worker job count.
  #[must_use]
  pub fn in_flight_job_cnt(&self) -> usize {
    self.total_in_flight.get()
  }

  /// Configured worker thread count.
  #[must_use]
  pub const fn worker_cnt(&self) -> usize {
    self.worker_li.len()
  }

  /// Updates the live link throughput estimate (bytes/s) consumed by `autozstd::Adaptive`.
  pub fn set_net_speed_bps(&self, bps: u64) {
    if bps > 0 {
      self.net_speed_bps.set(bps.max(MIN_NET_SPEED_BPS));
    }
  }

  /// Allocates a fresh job identifier.
  pub fn next_id(&mut self) -> u64 {
    let id = self.next_job_id;
    self.next_job_id = self.next_job_id.wrapping_add(1);
    id
  }

  /// Picks the least-loaded worker and submits `task` over its private SPSC ring.
  pub async fn submit(&self, task: ComputeTask) -> Result<()> {
    let target_idx = self
      .worker_li
      .iter()
      .enumerate()
      .min_by_key(|(_, slot)| slot.in_flight.get())
      .map(|(idx, _)| idx)
      .ok_or(Error::ChannelClosed)?;
    let slot = &self.worker_li[target_idx];
    let tx = slot.tx.as_ref().ok_or(Error::ChannelClosed)?;
    let job = WorkerJob {
      speed_bps: self.net_speed_bps.get(),
      fast_only: self.total_in_flight.get() >= self.worker_li.len().saturating_mul(2),
      task,
    };
    tx.send(job).await.map_err(|_| Error::ChannelClosed)?;
    // Increment only after enqueuing succeeds so future cancellation cannot underflow.
    slot.in_flight.set(slot.in_flight.get().saturating_add(1));
    self
      .total_in_flight
      .set(self.total_in_flight.get().saturating_add(1));
    Ok(())
  }

  fn record_worker_done(&self, worker_idx: usize) {
    if let Some(slot) = self.worker_li.get(worker_idx) {
      slot.in_flight.set(slot.in_flight.get().saturating_sub(1));
    }
    self
      .total_in_flight
      .set(self.total_in_flight.get().saturating_sub(1));
  }

  async fn recv_from_workers(&self) -> Result<ComputeOutput> {
    let rx = self.done_rx.as_ref().ok_or(Error::ChannelClosed)?;
    let (worker_idx, out) = rx.recv().await.map_err(|_| Error::ChannelClosed)?;
    self.record_worker_done(worker_idx);
    Ok(out)
  }

  fn try_recv_from_workers(&self) -> Option<ComputeOutput> {
    let (worker_idx, out) = self.done_rx.as_ref().and_then(|rx| rx.try_recv().ok())?;
    self.record_worker_done(worker_idx);
    Some(out)
  }

  fn prune_pending_order(&mut self) {
    if self.pending.is_empty() {
      self.pending_order.clear();
    } else if self.pending_order.len() > self.pending.len().saturating_mul(2).saturating_add(64) {
      self
        .pending_order
        .retain(|id| self.pending.contains_key(id));
    }
  }

  /// Receives the next completed compute output asynchronously, draining buffered outputs first.
  pub async fn recv(&mut self) -> Result<ComputeOutput> {
    while let Some(id) = self.pending_order.pop_front() {
      if let Some(out) = self.pending.remove(&id) {
        return Ok(out);
      }
    }
    self.recv_from_workers().await
  }

  /// Receives the completed output matching `job_id`, buffering out-of-order
  /// outputs in `pending` so no compute result is ever dropped.
  pub async fn recv_job(&mut self, job_id: u64) -> Result<ComputeOutput> {
    if let Some(out) = self.pending.remove(&job_id) {
      self.prune_pending_order();
      return Ok(out);
    }
    loop {
      let out = self.recv_from_workers().await?;
      let id = out.job_id();
      if id == job_id {
        return Ok(out);
      }
      self.pending_order.push_back(id);
      self.pending.insert(id, out);
    }
  }

  /// Receives the next completed output whose `job_id` belongs to `job_set`,
  /// buffering non-matching outputs in `pending`.
  pub async fn recv_any_in(&mut self, job_set: &HashSet<u64>) -> Result<ComputeOutput> {
    if !self.pending.is_empty() && !job_set.is_empty() {
      let hit_id = if self.pending.len() <= job_set.len() {
        self.pending.keys().find(|id| job_set.contains(id)).copied()
      } else {
        job_set
          .iter()
          .find(|id| self.pending.contains_key(id))
          .copied()
      };
      if let Some(id) = hit_id
        && let Some(out) = self.pending.remove(&id)
      {
        self.prune_pending_order();
        return Ok(out);
      }
    }
    loop {
      let out = self.recv_from_workers().await?;
      let id = out.job_id();
      if job_set.contains(&id) {
        return Ok(out);
      }
      self.pending_order.push_back(id);
      self.pending.insert(id, out);
    }
  }

  /// Non-blocking poll for a completed compute output.
  #[must_use]
  pub fn try_recv(&mut self) -> Option<ComputeOutput> {
    while let Some(id) = self.pending_order.pop_front() {
      if let Some(out) = self.pending.remove(&id) {
        return Some(out);
      }
    }
    self.try_recv_from_workers()
  }

  fn finish(&mut self) {
    for slot in &mut self.worker_li {
      slot.tx.take();
    }
    // Drop done_rx before joining so workers blocked on a full bounded done
    // queue receive a disconnect error and exit instead of deadlocking.
    self.done_rx.take();
    for slot in &mut self.worker_li {
      if let Some(handle) = slot.handle.take() {
        let _ = handle.join();
      }
    }
  }

  /// Closes the job channel and joins all worker threads.
  pub fn shutdown(mut self) {
    self.finish();
  }
}

impl Drop for ComputePool {
  fn drop(&mut self) {
    self.finish();
  }
}
