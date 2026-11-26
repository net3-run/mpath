use std::{
  collections::VecDeque,
  sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
  },
  thread::{self, JoinHandle, available_parallelism},
};

use autozstd::Level;
use ihash::HashSet;
use qio::{
  PlatPlatform,
  chan::{AsyncRx, MAsyncTx, MRx, MTx, mpmc, mpsc},
  topo::{CpuInfo, Platform, Topology, pin_current},
};

use crate::{
  Error, Result,
  pipeline::{ComputeOutput, ComputeTask, JOB_QUEUE_CAP, worker::execute_task},
  slab::Compressor,
};

/// Initial throughput assumption (16 MiB/s) so `autozstd` avoids ultra-slow levels
/// before sufficient wire bytes establish the true path speed.
const DEFAULT_NET_SPEED_BPS: u64 = 16 * 1024 * 1024;
/// Floor throughput fed to `autozstd::Adaptive` so idle pauses or slow-start
/// never drop into `Level::Best` (Level 19) CPU stalls.
const MIN_NET_SPEED_BPS: u64 = 4 * 1024 * 1024;

/// Releases one queued job slot on early future drop, channel error, or task completion.
struct FlightGuard<'a> {
  counter: &'a AtomicUsize,
  armed: bool,
}

impl<'a> FlightGuard<'a> {
  fn new(counter: &'a AtomicUsize) -> Self {
    Self {
      counter,
      armed: true,
    }
  }

  fn disarm(&mut self) {
    self.armed = false;
  }
}

impl Drop for FlightGuard<'_> {
  fn drop(&mut self) {
    if self.armed {
      self.counter.fetch_sub(1, Ordering::AcqRel);
    }
  }
}

/// CPU-pinned compute pool connected to Core 0 via bounded lock-free `qio`
/// channels (`mpmc::bounded_async_block` + `mpsc::bounded_block_async`).
pub struct ComputePool {
  job_tx: Option<MAsyncTx<mpmc::Ring<ComputeTask>>>,
  done_rx: Option<AsyncRx<mpsc::Ring<ComputeOutput>>>,
  pending: VecDeque<ComputeOutput>,
  net_speed_bps: Arc<AtomicU64>,
  in_flight_job_cnt: Arc<AtomicUsize>,
  worker_cnt: usize,
  worker_li: Vec<JoinHandle<()>>,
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

    let (job_tx, job_rx): (
      MAsyncTx<mpmc::Ring<ComputeTask>>,
      MRx<mpmc::Ring<ComputeTask>>,
    ) = mpmc::bounded_async_block(JOB_QUEUE_CAP);
    let (done_tx, done_rx): (
      MTx<mpsc::Ring<ComputeOutput>>,
      AsyncRx<mpsc::Ring<ComputeOutput>>,
    ) = mpsc::bounded_block_async(JOB_QUEUE_CAP);
    let net_speed_bps = Arc::new(AtomicU64::new(DEFAULT_NET_SPEED_BPS));
    let in_flight_job_cnt = Arc::new(AtomicUsize::new(0));

    let mut pool = Self {
      job_tx: Some(job_tx),
      done_rx: Some(done_rx),
      pending: VecDeque::new(),
      net_speed_bps: Arc::clone(&net_speed_bps),
      in_flight_job_cnt: Arc::clone(&in_flight_job_cnt),
      worker_cnt: count,
      worker_li: Vec::with_capacity(count),
      next_job_id: 1,
    };

    for idx in 0..count {
      let rx = job_rx.clone();
      let tx = done_tx.clone();
      let speed = Arc::clone(&net_speed_bps);
      let in_flight = Arc::clone(&in_flight_job_cnt);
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
          while let Ok(task) = rx.recv() {
            let output = {
              let _done = FlightGuard::new(&in_flight);
              execute_task(task, &mut compressor, &speed, &in_flight, count)
            };
            if tx.send(output).is_err() {
              break;
            }
          }
        })?;
      pool.worker_li.push(handle);
    }

    Ok(pool)
  }

  /// Current queued + executing worker job count.
  #[must_use]
  pub fn in_flight_job_cnt(&self) -> usize {
    self.in_flight_job_cnt.load(Ordering::Acquire)
  }

  /// Configured worker thread count.
  #[must_use]
  pub const fn worker_cnt(&self) -> usize {
    self.worker_cnt
  }

  /// Updates the live link throughput estimate (bytes/s) consumed by `autozstd::Adaptive`.
  pub fn set_net_speed_bps(&self, bps: u64) {
    if bps > 0 {
      self
        .net_speed_bps
        .store(bps.max(MIN_NET_SPEED_BPS), Ordering::Relaxed);
    }
  }

  /// Allocates a fresh job identifier.
  pub fn next_id(&mut self) -> u64 {
    let id = self.next_job_id;
    self.next_job_id = self.next_job_id.wrapping_add(1);
    id
  }

  /// Submits a compute task asynchronously with backpressure.
  pub async fn submit(&self, task: ComputeTask) -> Result<()> {
    let tx = self.job_tx.as_ref().ok_or(Error::ChannelClosed)?;
    self.in_flight_job_cnt.fetch_add(1, Ordering::AcqRel);
    let mut guard = FlightGuard::new(&self.in_flight_job_cnt);
    tx.send(task).await.map_err(|_| Error::ChannelClosed)?;
    // Transfer completion decrement responsibility to the worker consuming `task`.
    guard.disarm();
    Ok(())
  }

  /// Receives the next completed compute output asynchronously, draining buffered outputs first.
  pub async fn recv(&mut self) -> Result<ComputeOutput> {
    if let Some(out) = self.pending.pop_front() {
      return Ok(out);
    }
    let rx = self.done_rx.as_ref().ok_or(Error::ChannelClosed)?;
    rx.recv().await.map_err(|_| Error::ChannelClosed)
  }

  /// Receives the completed output matching `job_id`, buffering out-of-order
  /// outputs in `pending` so no compute result is ever dropped.
  pub async fn recv_job(&mut self, job_id: u64) -> Result<ComputeOutput> {
    if let Some(pos) = self.pending.iter().position(|out| out.job_id() == job_id)
      && let Some(out) = self.pending.swap_remove_back(pos)
    {
      return Ok(out);
    }
    loop {
      let rx = self.done_rx.as_ref().ok_or(Error::ChannelClosed)?;
      let out = rx.recv().await.map_err(|_| Error::ChannelClosed)?;
      if out.job_id() == job_id {
        return Ok(out);
      }
      self.pending.push_back(out);
    }
  }

  /// Receives the next completed output whose `job_id` belongs to `job_set`,
  /// buffering non-matching outputs in `pending`.
  pub async fn recv_any_in(&mut self, job_set: &HashSet<u64>) -> Result<ComputeOutput> {
    if let Some(pos) = self
      .pending
      .iter()
      .position(|out| job_set.contains(&out.job_id()))
      && let Some(out) = self.pending.swap_remove_back(pos)
    {
      return Ok(out);
    }
    loop {
      let rx = self.done_rx.as_ref().ok_or(Error::ChannelClosed)?;
      let out = rx.recv().await.map_err(|_| Error::ChannelClosed)?;
      if job_set.contains(&out.job_id()) {
        return Ok(out);
      }
      self.pending.push_back(out);
    }
  }

  /// Non-blocking poll for a completed compute output.
  #[must_use]
  pub fn try_recv(&mut self) -> Option<ComputeOutput> {
    if let Some(out) = self.pending.pop_front() {
      return Some(out);
    }
    self.done_rx.as_ref().and_then(|rx| rx.try_recv().ok())
  }

  fn finish(&mut self) {
    self.job_tx.take();
    // Drop done_rx before joining so workers blocked on a full bounded done
    // queue receive a disconnect error and exit instead of deadlocking.
    self.done_rx.take();
    for handle in self.worker_li.drain(..) {
      let _ = handle.join();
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
