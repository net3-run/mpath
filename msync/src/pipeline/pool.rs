use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  thread::{self, JoinHandle, available_parallelism},
};

use autozstd::{Adaptive, Level, NetSignal};
use hio::{
  chan::{AsyncRx, AsyncTx, MTx, mpsc, spsc},
  topo::{CpuInfo, allowed_cpu_li, pin_current},
};
use ihash::{HashMap, HashMapExt, HashSet};

use crate::{
  Error, Result,
  chunk::SMALL_FILE_MAX,
  pipeline::{ComputeOutput, ComputeTask, JOB_QUEUE_CAP, worker::execute_task},
  slab::{CompressPlan, CompressTelemetry, WorkerCodec},
};

/// Bounded capacity per dedicated Core 0 -> worker SPSC ring.
const PER_WORKER_CAP: usize = 64;

/// Initial throughput assumption (16 MiB/s) so `autozstd` avoids ultra-slow levels
/// before sufficient wire bytes establish the true path speed.
const DEFAULT_NET_SPEED_BPS: u64 = 16 * 1024 * 1024;

type DoneMsg = (bool, usize, u64, Vec<CompressTelemetry>, ComputeOutput);
type DoneTx = MTx<mpsc::Ring<DoneMsg>>;
type DoneRx = AsyncRx<mpsc::Ring<DoneMsg>>;

struct WorkerJob {
  plan: CompressPlan,
  job_bytes: u64,
  task: ComputeTask,
}

struct WorkerSlot {
  tx: Option<AsyncTx<spsc::Ring<WorkerJob>>>,
  in_flight: Cell<usize>,
  handle: Option<JoinHandle<()>>,
}

fn spawn_worker_group(
  prefix: &str,
  count: usize,
  is_scan: bool,
  pin_cpu: bool,
  cpu_li: &[CpuInfo],
  done_tx: &DoneTx,
) -> Result<Vec<WorkerSlot>> {
  let mut group = Vec::with_capacity(count);
  for idx in 0..count {
    let (tx, rx) = spsc::bounded_async_block::<WorkerJob>(PER_WORKER_CAP);
    let done = done_tx.clone();
    let pin_core = if pin_cpu && cpu_li.len() > 1 {
      Some(cpu_li[1 + (idx % (cpu_li.len() - 1))])
    } else {
      None
    };
    let handle = thread::Builder::new()
      .name(format!("{prefix}{idx}"))
      .spawn(move || {
        if let Some(cpu) = &pin_core {
          let _ = pin_current(cpu);
        }
        let mut codec = WorkerCodec::new();
        let mut small_buf = Vec::with_capacity(SMALL_FILE_MAX);
        let mut chunk_buf = Vec::new();
        let mut verify_buf = Vec::new();
        while let Ok(job) = rx.recv() {
          let (output, telemetry_li) = execute_task(
            job.task,
            job.plan,
            &mut codec,
            &mut small_buf,
            &mut chunk_buf,
            &mut verify_buf,
          );
          if done
            .send((is_scan, idx, job.job_bytes, telemetry_li, output))
            .is_err()
          {
            break;
          }
        }
      })?;
    group.push(WorkerSlot {
      tx: Some(tx),
      in_flight: Cell::new(0),
      handle: Some(handle),
    });
  }
  Ok(group)
}

/// CPU-pinned dual-lane compute pool connected to Core 0 via per-worker lock-free
/// `hio` SPSC queues and a single MPSC completion queue (zero atomics).
///
/// [`Adaptive`] lives exclusively on Core 0 so multi-worker speed/ratio updates
/// and pipeline backlog estimation share a single coherent online model. Heavy
/// tree scanning/verification (`scan_li`) runs on separate threads from Zstd/digest
/// compression (`codec_li`) so large-file hashing never head-of-line blocks packets.
pub struct ComputePool {
  codec_li: Vec<WorkerSlot>,
  scan_li: Vec<WorkerSlot>,
  done_rx: Option<DoneRx>,
  pending: HashMap<u64, ComputeOutput>,
  pending_order: VecDeque<u64>,
  adaptive: RefCell<Adaptive>,
  fixed_level: Option<Level>,
  compress_disabled: bool,
  net_speed_bps: Cell<u64>,
  total_in_flight: Cell<usize>,
  in_flight_bytes: Cell<u64>,
  next_job_id: u64,
}

impl ComputePool {
  /// Spawns `worker_cnt` codec threads + dedicated scan threads pinned to
  /// `core_li[1..]` (graceful 1-core fallback when fewer than 2 cores exist).
  pub fn new(pin_cpu: bool, worker_cnt: usize, fixed_level: Option<Level>) -> Result<Self> {
    Self::with_policy(pin_cpu, worker_cnt, fixed_level, false)
  }

  /// Spawns dual-pool compute threads with an explicit `compress_disabled` flag.
  pub fn with_policy(
    pin_cpu: bool,
    worker_cnt: usize,
    fixed_level: Option<Level>,
    compress_disabled: bool,
  ) -> Result<Self> {
    let cpu_li: Vec<CpuInfo> = allowed_cpu_li().unwrap_or_default();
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
    let scan_cnt = (count / 2).clamp(1, 2);

    let done_cap = JOB_QUEUE_CAP.max((count + scan_cnt).saturating_mul(PER_WORKER_CAP));
    let (done_tx, done_rx): (DoneTx, DoneRx) = mpsc::bounded_block_async(done_cap);

    let codec_li = spawn_worker_group("msync-c", count, false, pin_cpu, &cpu_li, &done_tx)?;
    let scan_li = spawn_worker_group("msync-s", scan_cnt, true, pin_cpu, &cpu_li, &done_tx)?;

    Ok(Self {
      codec_li,
      scan_li,
      done_rx: Some(done_rx),
      pending: HashMap::with_capacity(done_cap.min(256)),
      pending_order: VecDeque::with_capacity(done_cap.min(256)),
      adaptive: RefCell::new(Adaptive::new()),
      fixed_level,
      compress_disabled,
      net_speed_bps: Cell::new(DEFAULT_NET_SPEED_BPS),
      total_in_flight: Cell::new(0),
      in_flight_bytes: Cell::new(0),
      next_job_id: 1,
    })
  }

  /// Current queued + executing worker job count.
  #[must_use]
  pub fn in_flight_job_cnt(&self) -> usize {
    self.total_in_flight.get()
  }

  /// Configured codec worker thread count.
  #[must_use]
  pub const fn worker_cnt(&self) -> usize {
    self.codec_li.len()
  }

  /// Updates the live link throughput estimate (bytes/s) consumed by `autozstd::Adaptive`.
  pub fn set_net_speed_bps(&self, bps: u64) {
    if bps > 0 {
      self.net_speed_bps.set(bps);
    }
  }

  /// Allocates a fresh job identifier.
  pub fn next_id(&mut self) -> u64 {
    let id = self.next_job_id;
    self.next_job_id = self.next_job_id.wrapping_add(1);
    id
  }

  fn build_plan(&self, unit_bytes: usize) -> CompressPlan {
    if unit_bytes == 0 || self.compress_disabled {
      return CompressPlan::Disabled;
    }
    if let Some(level) = self.fixed_level {
      return CompressPlan::Fixed(level);
    }
    let workers = u16::try_from(self.codec_li.len())
      .unwrap_or(u16::MAX)
      .max(1);
    let sig = NetSignal::pipeline(
      self.net_speed_bps.get(),
      workers,
      self.in_flight_bytes.get(),
    );
    let choice_li = self.adaptive.borrow_mut().plan_buckets(unit_bytes, &sig);
    CompressPlan::Adaptive {
      choice_li,
      max_window_log: sig.max_window_log,
    }
  }

  /// Picks the least-loaded worker in the appropriate lane (`scan_li` vs `codec_li`)
  /// and submits `task` over its private SPSC ring.
  pub async fn submit(&mut self, task: ComputeTask) -> Result<()> {
    let is_scan = task.is_scan();
    let job_bytes = task.compress_bytes();
    let unit_bytes = task.compress_unit_bytes();
    let job = WorkerJob {
      plan: self.build_plan(unit_bytes),
      job_bytes,
      task,
    };
    let group = if is_scan {
      &mut self.scan_li
    } else {
      &mut self.codec_li
    };
    let target_idx = group
      .iter()
      .enumerate()
      .min_by_key(|(_, slot)| slot.in_flight.get())
      .map(|(idx, _)| idx)
      .ok_or(Error::ChannelClosed)?;
    let slot = &mut group[target_idx];
    let tx = slot.tx.as_mut().ok_or(Error::ChannelClosed)?;
    tx.send(job).await.map_err(|_| Error::ChannelClosed)?;
    // Increment only after enqueuing succeeds so future cancellation cannot underflow.
    slot.in_flight.set(slot.in_flight.get().saturating_add(1));
    self
      .total_in_flight
      .set(self.total_in_flight.get().saturating_add(1));
    self
      .in_flight_bytes
      .set(self.in_flight_bytes.get().saturating_add(job_bytes));
    Ok(())
  }

  fn record_worker_done(
    &self,
    is_scan: bool,
    worker_idx: usize,
    job_bytes: u64,
    telemetry_li: Vec<CompressTelemetry>,
  ) {
    let group = if is_scan {
      &self.scan_li
    } else {
      &self.codec_li
    };
    if let Some(slot) = group.get(worker_idx) {
      slot.in_flight.set(slot.in_flight.get().saturating_sub(1));
    }
    self
      .total_in_flight
      .set(self.total_in_flight.get().saturating_sub(1));
    self
      .in_flight_bytes
      .set(self.in_flight_bytes.get().saturating_sub(job_bytes));
    if !telemetry_li.is_empty() {
      let mut adaptive = self.adaptive.borrow_mut();
      for tel in telemetry_li {
        adaptive.observe_bucket(
          tel.level,
          tel.bucket,
          tel.raw_len,
          tel.wire_len,
          tel.elapsed_ns,
        );
      }
    }
  }

  async fn recv_from_workers(&mut self) -> Result<ComputeOutput> {
    let rx = self.done_rx.as_mut().ok_or(Error::ChannelClosed)?;
    let (is_scan, worker_idx, job_bytes, telemetry_li, out) =
      rx.recv().await.map_err(|_| Error::ChannelClosed)?;
    self.record_worker_done(is_scan, worker_idx, job_bytes, telemetry_li);
    Ok(out)
  }

  fn try_recv_from_workers(&mut self) -> Option<ComputeOutput> {
    let (is_scan, worker_idx, job_bytes, telemetry_li, out) =
      self.done_rx.as_ref().and_then(|rx| rx.try_recv().ok())?;
    self.record_worker_done(is_scan, worker_idx, job_bytes, telemetry_li);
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
        self
          .pending
          .keys()
          .find(|id| job_set.contains(*id))
          .copied()
      } else {
        job_set
          .iter()
          .find(|id| self.pending.contains_key(*id))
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
    for slot in &mut self.codec_li {
      slot.tx.take();
    }
    for slot in &mut self.scan_li {
      slot.tx.take();
    }
    // Drop done_rx before joining so workers blocked on a full bounded done
    // queue receive a disconnect error and exit instead of deadlocking.
    self.done_rx.take();
    for slot in &mut self.codec_li {
      if let Some(handle) = slot.handle.take() {
        let _ = handle.join();
      }
    }
    for slot in &mut self.scan_li {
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
