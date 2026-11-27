mod connect;
mod handler;
mod watch;

use std::time::{Duration, Instant};

use bytes::Bytes;
pub(crate) use handler::insert_metadata_placeholder;
use ihash::{HashMap, HashSet};
use mpath_core::StreamClass;
use mpath_qio::QioMpConn;

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::CatalogEntry,
  chunk::SMALL_FILE_MAX,
  engine::{
    SyncConfig, SyncStats,
    common::{PendingSig, TransferCtx, random_nonce},
  },
  ignore::IgnoreFilter,
  model::{LengthyEntry, Path as WillowPath, SubspaceId},
  pipeline::{async_remove_optional, async_write_atomic, is_valid_sync_rel},
  proto::{ChunkSelection, SyncFrame},
  security::SecureLink,
  space::{SyncScope, rel_to_fs_path},
};

/// Long-lived Willow25 metadata-first subscription & seeding session.
pub struct SubscriptionSession<A: SyncAuth + 'static> {
  pub(crate) conn: QioMpConn<SecureLink>,
  pub(crate) ctx: TransferCtx,
  pub(crate) cfg: SyncConfig,
  pub(crate) auth: A,
  pub(crate) scope: SyncScope,
  pub(crate) ignore_filter: IgnoreFilter,
  pub(crate) ctrl_tx: u32,
  pub(crate) smooth_tx: u32,
  pub(crate) started: Instant,
  pub(crate) epoch: u64,
  pub(crate) next_req_id: u32,
  pub(crate) active_req_map: HashMap<WillowPath, u32>,
  pub(crate) pending_small_set: HashSet<WillowPath>,
  pub(crate) pending_sig_map: HashMap<u32, PendingSig>,
  pub(crate) peer_subspace: SubspaceId,
}

impl<A: SyncAuth + 'static> SubscriptionSession<A> {
  /// Returns all catalog entries (including `available == 0` cloud placeholders).
  #[must_use]
  pub fn browse_catalog(&self, prefix: Option<&WillowPath>) -> Vec<LengthyEntry> {
    self.ctx.catalog.entry_li(prefix)
  }

  /// Automatically fetches entries matching `SyncConfig::rule_li` over
  /// `StreamClass::Smooth` (LEDBAT++ background mode).
  pub async fn run_background_sync(&mut self) -> Result<SyncStats> {
    let target_li: Vec<CatalogEntry> = self
      .ctx
      .catalog
      .prefix_entry_li(&self.scope.area.path_prefix)
      .into_iter()
      .filter(|entry| {
        !entry.tombstone
          && !entry.lengthy.is_complete()
          && self
            .cfg
            .rule_li
            .iter()
            .any(|rule| rule.matches(&entry.lengthy.entry.path))
      })
      .collect();

    for entry in target_li {
      self
        .start_fetch(&entry.lengthy.entry.path, StreamClass::Smooth)
        .await?;
    }

    while !self.pending_small_set.is_empty()
      || !self.pending_sig_map.is_empty()
      || !self.ctx.active_dl_map.is_empty()
    {
      self.drive_once(self.cfg.io_timeout).await?;
    }

    self.ctx.save_local_state().await?;
    Ok(self.stats())
  }

  /// Initiates an asynchronous fetch for `path` on `class` and returns its `req_id`.
  pub async fn start_fetch(&mut self, path: &WillowPath, class: StreamClass) -> Result<u32> {
    let entry = self
      .ctx
      .catalog
      .get(path)
      .cloned()
      .ok_or_else(|| Error::NotFound(path.to_string()))?;
    if entry.tombstone {
      return Err(Error::NotFound(path.to_string()));
    }
    let rel = path.as_rel();
    if entry.lengthy.entry.payload_len == 0 {
      async_write_atomic(
        &self.cfg.root,
        rel,
        Bytes::new(),
        random_nonce()?,
        entry.lengthy.entry.timestamp.as_u64(),
      )
      .await?;
      self.ctx.catalog.set_available(path, 0);
      self
        .ctx
        .baseline
        .set(rel.to_owned(), entry.lengthy.entry.payload_digest);
      return Ok(0);
    }

    let file_id = self
      .ctx
      .remote_id_by_path(path)
      .ok_or_else(|| Error::NotFound(path.to_string()))?;
    let req_id = self.next_req_id;
    self.next_req_id = self.next_req_id.wrapping_add(1);
    self.active_req_map.insert(path.clone(), req_id);

    if entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
      self.pending_small_set.insert(path.clone());
      self
        .ctx
        .send_frame(
          self.conn.handle(),
          self.ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id,
            file_id,
            expected_root: entry.lengthy.entry.payload_digest,
            stream_class: class,
            retry: false,
            selection: ChunkSelection::FullFile,
          },
        )
        .await?;
      return Ok(req_id);
    }

    let has_local_baseline = self
      .ctx
      .cache
      .get_entry(rel)
      .is_some_and(|cached| cached.size as usize > SMALL_FILE_MAX);
    if has_local_baseline {
      self.pending_sig_map.insert(
        file_id,
        PendingSig {
          remote: entry.clone(),
          stream_class: class,
        },
      );
      self
        .ctx
        .send_frame(
          self.conn.handle(),
          self.ctrl_tx,
          &SyncFrame::GetSig {
            req_id,
            file_id,
            expected_root: entry.lengthy.entry.payload_digest,
          },
        )
        .await?;
    } else {
      let active = self.ctx.begin_full_download(file_id, &entry).await?;
      self.ctx.active_dl_map.insert(file_id, active);
      self
        .ctx
        .send_frame(
          self.conn.handle(),
          self.ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id,
            file_id,
            expected_root: entry.lengthy.entry.payload_digest,
            stream_class: class,
            retry: false,
            selection: ChunkSelection::FullFile,
          },
        )
        .await?;
    }
    Ok(req_id)
  }

  /// Fetches `path` on demand (typically `StreamClass::Highspeed`) and awaits completion.
  pub async fn fetch_path(&mut self, path: &WillowPath, class: StreamClass) -> Result<()> {
    let _ = self.start_fetch(path, class).await?;
    let file_id = self.ctx.remote_id_by_path(path).unwrap_or(0);
    while self.pending_small_set.contains(path)
      || (file_id != 0
        && (self.pending_sig_map.contains_key(&file_id)
          || self.ctx.active_dl_map.contains_key(&file_id)))
    {
      self.drive_once(self.cfg.io_timeout).await?;
    }
    self.ctx.save_local_state().await?;
    Ok(())
  }

  /// Hot-switches the congestion lane (`Highspeed` <-> `Smooth`) of an active
  /// transfer without reconnecting.
  pub async fn set_transfer_cc(&mut self, path: &WillowPath, class: StreamClass) -> Result<()> {
    if let Some(&req_id) = self.active_req_map.get(path) {
      self
        .ctx
        .send_frame(
          self.conn.handle(),
          self.ctrl_tx,
          &SyncFrame::TransferCc {
            req_id,
            stream_class: class,
          },
        )
        .await?;
    }
    Ok(())
  }

  /// Dehydrates a locally downloaded entry back to `available == 0` without
  /// deleting the remote copy or emitting a tombstone.
  pub async fn forget_payload(&mut self, path: &WillowPath) -> Result<bool> {
    let rel = path.as_rel();
    if !is_valid_sync_rel(rel) {
      return Err(Error::PathEscape);
    }
    let ok = self.ctx.catalog.forget_payload(path);
    if ok {
      let fs_path = rel_to_fs_path(&self.cfg.root, rel)?;
      async_remove_optional(&fs_path).await?;
      self.ctx.baseline.remove(rel);
      self.ctx.cache.remove(rel);
      self.ctx.save_local_state().await?;
    }
    Ok(ok)
  }

  /// Current session statistics snapshot.
  #[must_use]
  pub fn stats(&self) -> SyncStats {
    let elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (total_files, logical_bytes) = self.ctx.catalog.logical_total(&self.scope.area.path_prefix);
    let root_digest = self
      .ctx
      .catalog
      .directory_root_digest(&self.scope.area.path_prefix);
    let mp_stat = self.conn.stats();
    let ports_used = super::active_port_cnt(&self.conn);
    let secs = (elapsed_ms as f64 / 1000.0).max(0.001);
    let throughput_mbps = (self.ctx.counter.wire_byte_cnt as f64 * 8.0) / (secs * 1_000_000.0);
    SyncStats {
      elapsed_ms,
      total_files,
      logical_bytes,
      wire_bytes: self.ctx.counter.wire_byte_cnt,
      compressed_bytes: self.ctx.counter.compressed_byte_cnt,
      reused_bytes: self.ctx.counter.reused_byte_cnt,
      throughput_mbps,
      cc_mode: self.cfg.cc_mode,
      ports_used,
      loss_retransmits: mp_stat.retransmit_pkt_cnt,
      loss_ppm: mp_stat.loss_ppm,
      root_digest,
      pack_frame_cnt: self.ctx.counter.pack_frame_cnt,
      data_frame_cnt: self.ctx.counter.data_frame_cnt,
      raw_frame_cnt: self.ctx.counter.raw_frame_cnt,
      zstd_frame_cnt: self.ctx.counter.zstd_frame_cnt,
      conflict_cnt: self.ctx.counter.conflict_cnt,
      dry_run: self.cfg.dry_run,
      planned_push_li: Vec::new(),
      planned_pull_li: Vec::new(),
      planned_delete_li: Vec::new(),
    }
  }

  /// Gracefully closes the subscription session and returns final statistics.
  pub async fn close(mut self) -> Result<SyncStats> {
    let (file_cnt, logical_byte_cnt) = self.ctx.catalog.logical_total(&self.scope.area.path_prefix);
    let root_digest = self
      .ctx
      .catalog
      .directory_root_digest(&self.scope.area.path_prefix);
    if self
      .ctx
      .send_frame(
        self.conn.handle(),
        self.ctrl_tx,
        &SyncFrame::Done {
          epoch: self.epoch,
          root_digest,
          logical_byte_cnt,
          file_cnt,
        },
      )
      .await
      .is_ok()
    {
      // Wait for peer's Done ack before closing so server does not observe Closed mid-reply.
      let ack_wait = self.cfg.io_timeout.min(Duration::from_secs(2));
      while let Ok(frame_li) = self
        .ctx
        .recv_frame_batch(self.conn.handle(), ack_wait)
        .await
      {
        let mut done_ack = false;
        let mut non_done = Vec::new();
        for (sid, frame) in frame_li {
          if matches!(frame, SyncFrame::Done { .. }) {
            done_ack = true;
          } else {
            non_done.push((sid, frame));
          }
        }
        if !non_done.is_empty() {
          let _ = self.drive_frame_batch(non_done).await;
        }
        if done_ack {
          break;
        }
      }
    }
    let _ = self.ctx.save_local_state().await;
    let stats = self.stats();
    let _ = self.conn.handle().close().await;
    self.ctx.pool.shutdown();
    Ok(stats)
  }
}
