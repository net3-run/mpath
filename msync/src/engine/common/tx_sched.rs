use std::{collections::VecDeque, rc::Rc};

use ihash::{HashMap, HashMapExt};
use log::trace;
use mpath_core::{SessionStats, StreamClass};
use mpath_link::AsyncLink;
use mpath_qio::{MpShardHandle, QioMpConn, SlabPage};
use qio::fs::{File, OpenOpt};

use crate::{
  Result,
  catalog::CatalogEntry,
  engine::common::{MAX_ACTIVE_LARGE_FILES, TransferCtx, transfer::group_small_entry_li},
  pipeline::{ComputeOutput, ComputeTask, async_read_slice_file},
  proto::SyncFrame,
  space::rel_to_fs_path_cached,
};

const MAX_TX_COMPRESS_INFLIGHT: usize = 8;
const MAX_TX_SUBMIT_PER_PUMP: usize = 4;
const MAX_PACK_INFLIGHT: usize = 4;
/// Minimum outbound backlog before backpressure stops enqueuing new work.
const MIN_TX_BACKLOG_BYTE: u64 = 4 * 1024 * 1024;

/// Backlog ceiling: four bandwidth-delay products, floored at 4 MiB.
///
/// Queueing more than a few BDPs only adds bufferbloat on slow WAN paths and
/// delays cancellation, so `pump_submit` pauses while the transport queue is
/// at or above this window.
#[must_use]
fn send_queue_limit(st: &SessionStats) -> u64 {
  let rate = st.delivery_rate_bps.max(st.pacing_rate_bps);
  let srtt_us = u64::try_from(st.srtt.as_micros()).unwrap_or(u64::MAX);
  let bdp = rate.saturating_mul(srtt_us) / 1_000_000;
  bdp.saturating_mul(4).max(MIN_TX_BACKLOG_BYTE)
}

/// Parameters for enqueuing a pooled large-file response stream on the server.
pub(crate) struct PooledTxReq {
  pub req_id: u32,
  pub file_id: u32,
  pub stream_class: StreamClass,
  pub entry: CatalogEntry,
  pub index_li: Vec<u32>,
}

struct QueuedTxStream {
  req_id: u32,
  file_id: u32,
  out_stream: Option<u32>,
  stream_class: StreamClass,
  pooled: bool,
  entry: CatalogEntry,
  index_li: Vec<u32>,
}

struct ActiveTxStream {
  req_id: u32,
  file_id: u32,
  out_stream: u32,
  pooled: bool,
  file: File,
  entry: CatalogEntry,
  offset_li: Rc<[u64]>,
  index_li: Vec<u32>,
  next_idx: usize,
}

/// Non-blocking round-robin outbound scheduler multiplexing chunk compression
/// across up to `MAX_ACTIVE_LARGE_FILES` open files and pooled mpath streams
/// alongside small-file super-slab packing.
pub(crate) struct TxScheduler {
  queued_large: VecDeque<QueuedTxStream>,
  active_large: Vec<ActiveTxStream>,
  rr_cursor: usize,
  chunk_job_map: HashMap<u64, (u32, u32, bool)>,
  req_stream_map: HashMap<u32, (u32, StreamClass)>,
  req_class_map: HashMap<u32, StreamClass>,
  req_pending_cnt: HashMap<u32, usize>,
  free_stream_li: Vec<(u32, StreamClass)>,
  queued_pack: VecDeque<(u32, Vec<CatalogEntry>)>,
  pack_job_map: HashMap<u64, (u32, u64)>,
  next_batch_id: u32,
  /// Set by `pump_submit` when the transport backlog exceeds its window.
  send_full: bool,
}

impl TxScheduler {
  pub(crate) fn new() -> Self {
    Self {
      queued_large: VecDeque::new(),
      active_large: Vec::new(),
      rr_cursor: 0,
      chunk_job_map: HashMap::new(),
      req_stream_map: HashMap::new(),
      req_class_map: HashMap::new(),
      req_pending_cnt: HashMap::new(),
      free_stream_li: Vec::new(),
      queued_pack: VecDeque::new(),
      pack_job_map: HashMap::new(),
      next_batch_id: 1,
      send_full: false,
    }
  }

  pub(crate) fn enqueue_pooled(&mut self, req: PooledTxReq) {
    let valid_li = filter_valid_index_li(&req.entry, req.index_li);
    if valid_li.is_empty() {
      return;
    }
    *self.req_pending_cnt.entry(req.req_id).or_insert(0) += valid_li.len();
    self.req_class_map.insert(req.req_id, req.stream_class);
    self.queued_large.push_back(QueuedTxStream {
      req_id: req.req_id,
      file_id: req.file_id,
      out_stream: None,
      stream_class: req.stream_class,
      pooled: true,
      entry: req.entry,
      index_li: valid_li,
    });
  }

  pub(crate) fn enqueue_on_stream(
    &mut self,
    out_stream: u32,
    req_id: u32,
    file_id: u32,
    entry: CatalogEntry,
    index_li: Vec<u32>,
  ) {
    let valid_li = filter_valid_index_li(&entry, index_li);
    if valid_li.is_empty() {
      return;
    }
    self.queued_large.push_back(QueuedTxStream {
      req_id,
      file_id,
      out_stream: Some(out_stream),
      stream_class: StreamClass::Highspeed,
      pooled: false,
      entry,
      index_li: valid_li,
    });
  }

  pub(crate) fn enqueue_small_li(&mut self, out_stream: u32, entry_li: &[CatalogEntry]) {
    for group in group_small_entry_li(entry_li) {
      self.queued_pack.push_back((out_stream, group));
    }
  }

  pub(crate) async fn set_req_class(
    &mut self,
    handle: &MpShardHandle,
    req_id: u32,
    stream_class: StreamClass,
  ) -> Result<()> {
    if self.req_pending_cnt.contains_key(&req_id) {
      self.req_class_map.insert(req_id, stream_class);
    }
    if let Some((stream, cur_class)) = self.req_stream_map.get_mut(&req_id)
      && *cur_class != stream_class
    {
      handle.set_stream_class(*stream, stream_class).await?;
      *cur_class = stream_class;
    }
    Ok(())
  }

  #[must_use]
  pub(crate) fn has_pending(&self) -> bool {
    !self.queued_large.is_empty()
      || !self.active_large.is_empty()
      || !self.chunk_job_map.is_empty()
      || !self.queued_pack.is_empty()
      || !self.pack_job_map.is_empty()
  }

  #[must_use]
  pub(crate) fn has_inflight(&self) -> bool {
    !self.chunk_job_map.is_empty() || !self.pack_job_map.is_empty()
  }

  #[must_use]
  pub(crate) fn has_submittable(&self) -> bool {
    !self.send_full
      && ((self.chunk_job_map.len() < MAX_TX_COMPRESS_INFLIGHT
        && (!self.active_large.is_empty() || !self.queued_large.is_empty()))
        || (self.pack_job_map.len() < MAX_PACK_INFLIGHT && !self.queued_pack.is_empty()))
  }

  async fn acquire_pooled_stream(
    &mut self,
    handle: &MpShardHandle,
    req_id: u32,
    fallback_class: StreamClass,
  ) -> Result<u32> {
    let want_class = self
      .req_class_map
      .get(&req_id)
      .copied()
      .unwrap_or(fallback_class);
    if let Some(&(stream, cur_class)) = self.req_stream_map.get(&req_id) {
      if cur_class != want_class {
        handle.set_stream_class(stream, want_class).await?;
        self.req_stream_map.insert(req_id, (stream, want_class));
      }
      return Ok(stream);
    }
    let stream = if let Some((stream, cur_class)) = self.free_stream_li.pop() {
      if cur_class != want_class {
        handle.set_stream_class(stream, want_class).await?;
      }
      stream
    } else {
      handle.open_stream(want_class, false).await?
    };
    self.req_stream_map.insert(req_id, (stream, want_class));
    Ok(stream)
  }

  fn release_pooled_chunk(&mut self, req_id: u32) {
    let Some(rem) = self.req_pending_cnt.get_mut(&req_id) else {
      return;
    };
    *rem = rem.saturating_sub(1);
    if *rem == 0 {
      self.req_pending_cnt.remove(&req_id);
      self.req_class_map.remove(&req_id);
      if let Some(stream_entry) = self.req_stream_map.remove(&req_id) {
        self.free_stream_li.push(stream_entry);
      }
    }
  }

  pub(crate) async fn pump_submit(
    &mut self,
    ctx: &mut TransferCtx,
    handle: &MpShardHandle,
    st: SessionStats,
  ) -> Result<()> {
    // Slow WAN links must not fill the bounded TX queue with megabytes of
    // compressed chunks; wait for the wire to drain instead.
    self.send_full = st.send_queue >= send_queue_limit(&st);
    if self.send_full {
      return Ok(());
    }
    while self.active_large.len() < MAX_ACTIVE_LARGE_FILES {
      let Some(queued) = self.queued_large.pop_front() else {
        break;
      };
      let out_stream = match queued.out_stream {
        Some(s) => s,
        None => {
          self
            .acquire_pooled_stream(handle, queued.req_id, queued.stream_class)
            .await?
        }
      };
      let rel = queued.entry.lengthy.entry.path.as_rel();
      let fs_path = rel_to_fs_path_cached(&ctx.root, rel, &mut ctx.verified_dir_set)?;
      let file = OpenOpt::new().read(true).open(&fs_path).await?;
      let offset_li = Rc::clone(&queued.entry.chunk_off_li);
      self.active_large.push(ActiveTxStream {
        req_id: queued.req_id,
        file_id: queued.file_id,
        out_stream,
        pooled: queued.pooled,
        file,
        entry: queued.entry,
        offset_li,
        index_li: queued.index_li,
        next_idx: 0,
      });
    }

    let mut submitted = 0usize;
    while submitted < MAX_TX_SUBMIT_PER_PUMP
      && self.chunk_job_map.len() < MAX_TX_COMPRESS_INFLIGHT
      && !self.active_large.is_empty()
    {
      let active_len = self.active_large.len();
      let idx = self.rr_cursor % active_len;
      let stream_done = {
        let active = &mut self.active_large[idx];
        let chunk_index = active.index_li[active.next_idx];
        active.next_idx += 1;
        let meta = active.entry.chunk_li[chunk_index as usize];
        let offset = active
          .offset_li
          .get(chunk_index as usize)
          .copied()
          .unwrap_or(0);
        let raw = async_read_slice_file(&active.file, offset, meta.len as usize).await?;
        let job_id = ctx.pool.next_id();
        ctx
          .pool
          .submit(ComputeTask::CompressChunk {
            job_id,
            req_id: active.req_id,
            file_id: active.file_id,
            chunk_index,
            offset,
            digest: meta.digest,
            raw,
          })
          .await?;
        self
          .chunk_job_map
          .insert(job_id, (active.out_stream, active.req_id, active.pooled));
        submitted += 1;
        active.next_idx >= active.index_li.len()
      };
      if stream_done {
        let finished = self.active_large.swap_remove(idx);
        let _ = finished.file.close().await;
      } else {
        self.rr_cursor = idx + 1;
      }
    }

    while self.pack_job_map.len() < MAX_PACK_INFLIGHT {
      let Some((out_stream, group)) = self.queued_pack.pop_front() else {
        break;
      };
      let (job_id, logical_bytes) = ctx.submit_small_pack_group(group).await?;
      self
        .pack_job_map
        .insert(job_id, (out_stream, logical_bytes));
    }

    Ok(())
  }

  pub(crate) async fn finish_output<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    ctx: &mut TransferCtx,
    conn: &QioMpConn<L>,
    out: ComputeOutput,
  ) -> Result<Option<ComputeOutput>> {
    let handle = conn.handle();
    match out {
      ComputeOutput::CompressChunk {
        job_id,
        req_id,
        file_id,
        chunk_index,
        offset,
        raw_len,
        digest,
        comp_type,
        payload,
      } => {
        let Some((out_stream, tracked_req_id, pooled)) = self.chunk_job_map.remove(&job_id) else {
          return Ok(Some(ComputeOutput::CompressChunk {
            job_id,
            req_id,
            file_id,
            chunk_index,
            offset,
            raw_len,
            digest,
            comp_type,
            payload,
          }));
        };
        trace!(
          "tx chunk file_id={file_id} idx={chunk_index} off={offset} raw={raw_len} enc={}",
          payload.len()
        );
        ctx.counter.data_frame_cnt += 1;
        ctx.counter.record_codec(comp_type, payload.len());
        ctx.add_logical_progress(u64::from(raw_len));
        ctx.sync_net_speed(conn);
        ctx.pacer.pace(payload.len()).await;
        ctx
          .send_frame(
            handle,
            out_stream,
            &SyncFrame::DataFrame {
              req_id,
              file_id,
              chunk_index,
              offset,
              raw_len,
              chunk_digest: digest,
              comp_type,
              payload,
            },
          )
          .await?;
        if pooled {
          self.release_pooled_chunk(tracked_req_id);
        }
        Ok(None)
      }
      ComputeOutput::PackSmallBatch { job_id, result } => {
        let Some((out_stream, logical_bytes)) = self.pack_job_map.remove(&job_id) else {
          return Ok(Some(ComputeOutput::PackSmallBatch { job_id, result }));
        };
        let mut batch_id = self.next_batch_id;
        let packed_li = result?;
        let frame_cnt = u32::try_from(packed_li.len()).unwrap_or(1);
        self.next_batch_id = batch_id.wrapping_add(frame_cnt.max(1));
        ctx
          .send_packed_batch_li(conn, out_stream, packed_li, logical_bytes, &mut batch_id)
          .await?;
        Ok(None)
      }
      other => Ok(Some(other)),
    }
  }
}

fn filter_valid_index_li(entry: &CatalogEntry, mut index_li: Vec<u32>) -> Vec<u32> {
  let limit = entry.chunk_li.len();
  index_li.retain(|&idx| (idx as usize) < limit);
  index_li
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::{MIN_TX_BACKLOG_BYTE, TxScheduler, send_queue_limit};

  #[test]
  fn send_queue_limit_floors_at_4mib() {
    let st = mpath_core::SessionStats::default();
    assert_eq!(send_queue_limit(&st), MIN_TX_BACKLOG_BYTE);
  }

  #[test]
  fn send_queue_limit_tracks_four_bdp() {
    let st = mpath_core::SessionStats {
      delivery_rate_bps: 100 * 1024 * 1024,
      srtt: Duration::from_millis(100),
      ..mpath_core::SessionStats::default()
    };
    // 100 MB/s * 100 ms = 10 MiB BDP, so the ceiling is 40 MiB.
    assert_eq!(send_queue_limit(&st), 40 * 1024 * 1024);
  }

  #[test]
  fn send_full_suppresses_submittable_work() {
    let mut sched = TxScheduler::new();
    sched.queued_pack.push_back((0, Vec::new()));
    assert!(sched.has_submittable());
    sched.send_full = true;
    assert!(!sched.has_submittable());
  }
}
