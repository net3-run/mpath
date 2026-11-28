use std::{mem, time::Duration};

use ihash::{HashSet, HashSetExt};

use crate::{
  Result,
  auth::{AuthSession, SeedPolicy, SyncAuth},
  catalog::CatalogEntry,
  chunk::SMALL_FILE_MAX,
  engine::{
    client::map_remote_error,
    common::{EarlyDataFrame, InboundChunkSig, MAX_RX_PIPELINE, TransferCtx},
    session::SubscriptionSession,
  },
  ignore::IgnoreFilter,
  model::{Entry, PayloadDigest},
  pipeline::{async_remove_optional, is_valid_sync_rel},
  proto::{SyncEntryMeta, SyncFrame},
  space::{SyncScope, rel_to_fs_path},
};

impl<A: SyncAuth + 'static> SubscriptionSession<A> {
  /// Drives one network receive + compute + disk write round for active fetches.
  pub async fn drive_once(&mut self, wait: Duration) -> Result<()> {
    self
      .ctx
      .pool
      .set_net_speed_bps(self.conn.stats().delivery_rate_bps);
    let frame_li = self.ctx.recv_frame_batch(self.conn.handle(), wait).await?;
    self.drive_frame_batch(frame_li).await
  }

  pub(crate) async fn drive_frame_batch(
    &mut self,
    mut frame_li: Vec<(u32, SyncFrame)>,
  ) -> Result<()> {
    let mut decompress_inflight: HashSet<u64> = HashSet::new();
    let mut idx = 0usize;
    while idx < frame_li.len() {
      let (_, frame) = mem::replace(
        &mut frame_li[idx],
        (
          0,
          SyncFrame::ErrorMsg {
            code: 0,
            message: String::new(),
          },
        ),
      );
      idx += 1;
      match frame {
        SyncFrame::DataFrame {
          file_id,
          chunk_index,
          offset,
          raw_len,
          chunk_digest,
          comp_type,
          payload,
          ..
        } => {
          if let Some(job_id) = self
            .ctx
            .submit_inbound_data_frame(
              file_id,
              EarlyDataFrame {
                chunk_index,
                offset,
                raw_len,
                chunk_digest,
                comp_type,
                payload,
              },
            )
            .await?
          {
            decompress_inflight.insert(job_id);
            if decompress_inflight.len() >= MAX_RX_PIPELINE {
              let done_li = self
                .ctx
                .drain_decompress_jobs(&mut decompress_inflight, MAX_RX_PIPELINE / 2)
                .await?;
              for done_path in done_li {
                self.active_req_map.remove(&done_path);
              }
            }
          }
        }
        other => {
          if !decompress_inflight.is_empty() {
            let done_li = self
              .ctx
              .drain_decompress_jobs(&mut decompress_inflight, 0)
              .await?;
            for done_path in done_li {
              self.active_req_map.remove(&done_path);
            }
          }
          self
            .handle_async_frame(other, &mut decompress_inflight)
            .await?;
        }
      }
      if idx == frame_li.len()
        && !decompress_inflight.is_empty()
        && decompress_inflight.len() < MAX_RX_PIPELINE
      {
        let extra = self.ctx.try_recv_frame_batch(self.conn.handle())?;
        if !extra.is_empty() {
          frame_li.extend(extra);
        }
      }
    }
    if !decompress_inflight.is_empty() {
      let done_li = self
        .ctx
        .drain_decompress_jobs(&mut decompress_inflight, 0)
        .await?;
      for done_path in done_li {
        self.active_req_map.remove(&done_path);
      }
    }
    Ok(())
  }

  async fn handle_async_frame(
    &mut self,
    frame: SyncFrame,
    decompress_inflight: &mut HashSet<u64>,
  ) -> Result<()> {
    match frame {
      SyncFrame::PackBatchFrame {
        comp_type, payload, ..
      } => {
        let applied_li = self
          .ctx
          .apply_pack_batch_frame(
            comp_type,
            payload,
            self.peer_subspace,
            None::<(&A, &AuthSession)>,
            &self.pending_small_set,
            false,
          )
          .await?;
        for path in applied_li {
          self.pending_small_set.remove(&path);
          self.active_req_map.remove(&path);
        }
      }
      SyncFrame::ChunkSig {
        file_id,
        root_digest,
        chunk_avg_len,
        comp_type,
        payload,
        ..
      } => {
        if let Some(done_path) = self
          .ctx
          .complete_pending_sig(
            self.conn.handle(),
            self.ctrl_tx,
            InboundChunkSig {
              file_id,
              root_digest,
              chunk_avg_len,
              comp_type,
              payload,
            },
            &mut self.pending_sig_map,
            decompress_inflight,
          )
          .await?
        {
          self.active_req_map.remove(&done_path);
        }
      }
      SyncFrame::GetSig {
        req_id,
        file_id,
        expected_root,
      } => {
        if self.cfg.seed_policy == SeedPolicy::Off {
          self
            .ctx
            .send_frame(
              self.conn.handle(),
              self.ctrl_tx,
              &SyncFrame::ErrorMsg {
                code: 403,
                message: "seeding disabled".to_owned(),
              },
            )
            .await?;
          return Ok(());
        }
        if let Some(path) = self.ctx.local_path_by_id(file_id).cloned()
          && let Some(entry) = self.ctx.catalog.get(&path).cloned()
          && !entry.tombstone
          && entry.lengthy.is_complete()
          && entry.lengthy.entry.payload_digest == expected_root
        {
          self
            .ctx
            .send_chunk_sig(self.conn.handle(), self.ctrl_tx, req_id, file_id, &entry)
            .await?;
        }
      }
      SyncFrame::PackNeed {
        req_id, item_li, ..
      } => {
        if self.cfg.seed_policy == SeedPolicy::Off {
          self
            .ctx
            .send_frame(
              self.conn.handle(),
              self.ctrl_tx,
              &SyncFrame::ErrorMsg {
                code: 403,
                message: "seeding disabled".to_owned(),
              },
            )
            .await?;
          return Ok(());
        }
        let mut entry_li = Vec::with_capacity(item_li.len());
        for (file_id, expected_root) in item_li {
          if let Some(path) = self.ctx.local_path_by_id(file_id).cloned()
            && let Some(entry) = self.ctx.catalog.get(&path).cloned()
            && !entry.tombstone
            && entry.lengthy.is_complete()
            && entry.lengthy.entry.payload_digest == expected_root
            && entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX
          {
            entry_li.push(entry);
          }
        }
        if !entry_li.is_empty() {
          self
            .ctx
            .stream_small_pack_batch_li(&self.conn, self.smooth_tx, &entry_li, req_id)
            .await?;
        }
      }
      SyncFrame::ChunkNeed {
        req_id,
        file_id,
        expected_root,
        selection,
        ..
      } => {
        if self.cfg.seed_policy == SeedPolicy::Off {
          self
            .ctx
            .send_frame(
              self.conn.handle(),
              self.ctrl_tx,
              &SyncFrame::ErrorMsg {
                code: 403,
                message: "seeding disabled".to_owned(),
              },
            )
            .await?;
          return Ok(());
        }
        if let Some(path) = self.ctx.local_path_by_id(file_id).cloned()
          && let Some(entry) = self.ctx.catalog.get(&path).cloned()
          && !entry.tombstone
          && entry.lengthy.is_complete()
          && entry.lengthy.entry.payload_digest == expected_root
        {
          if entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
            self
              .ctx
              .stream_small_pack_batch_li(&self.conn, self.smooth_tx, &[entry], req_id)
              .await?;
          } else {
            let mut index_li = selection.to_index_li();
            if index_li.is_empty() && !entry.chunk_li.is_empty() {
              index_li = (0..u32::try_from(entry.chunk_li.len()).unwrap_or(u32::MAX)).collect();
            }
            self
              .ctx
              .stream_file_chunk_li(
                &self.conn,
                self.smooth_tx,
                req_id,
                file_id,
                &entry,
                &index_li,
              )
              .await?;
          }
        }
      }
      SyncFrame::NotifyDelta {
        upsert_li,
        tombstone_li,
        ..
      } => {
        for meta in upsert_li {
          insert_metadata_placeholder(&self.scope, &self.ignore_filter, &mut self.ctx, meta);
        }
        for tm in tombstone_li {
          let rel = tm.path.as_rel();
          if self.ignore_filter.is_ignored(rel, false) {
            continue;
          }
          if is_valid_sync_rel(rel) {
            let fs_path = rel_to_fs_path(&self.cfg.root, rel)?;
            async_remove_optional(&fs_path).await?;
            self.ctx.baseline.remove(rel);
            self.ctx.cache.remove(rel);
          }
          let e = Entry::new(tm.subspace, tm.path, tm.timestamp, 0, PayloadDigest::ZERO);
          self.ctx.catalog.put(CatalogEntry::tombstone_entry(e));
        }
      }
      SyncFrame::ErrorMsg { code, message } => {
        return Err(map_remote_error(code, message));
      }
      _ => {}
    }
    Ok(())
  }
}

pub(crate) fn insert_metadata_placeholder(
  scope: &SyncScope,
  ignore_filter: &IgnoreFilter,
  ctx: &mut TransferCtx,
  meta: SyncEntryMeta,
) {
  let file_id = meta.file_id;
  let path = meta.lengthy.entry.path.clone();
  let rel = path.as_rel();
  if !scope.includes_path(&path) || !is_valid_sync_rel(rel) || ignore_filter.is_ignored(rel, false)
  {
    return;
  }
  ctx.register_remote_file_id(file_id, path.clone());
  if let Some(existing) = ctx.catalog.get(&path)
    && !existing.tombstone
    && existing.lengthy.is_complete()
    && existing.lengthy.entry.payload_digest == meta.lengthy.entry.payload_digest
  {
    return;
  }
  ctx.catalog.put(CatalogEntry::from_remote_meta(meta));
}
