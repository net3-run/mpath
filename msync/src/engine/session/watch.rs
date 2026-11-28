use std::time::{Duration, Instant};

use ihash::{HashMap, HashMapExt};
use qio::time::sleep;

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::{CatalogEntry, SyncCatalog},
  chunk::SMALL_FILE_MAX,
  engine::{
    common::{detect_deleted_li, now_ns},
    session::SubscriptionSession,
  },
  ignore::IgnoreConfig,
  model::Path as WillowPath,
  proto::{SyncEntryMeta, SyncFrame, TombstoneMeta},
};

impl<A: SyncAuth + 'static> SubscriptionSession<A> {
  /// Scans local changes since the last snapshot and pushes incremental
  /// `NotifyDelta` + `PackBatchFrame` / `DataFrame` updates (`--watch`).
  pub async fn push_watch_delta(&mut self) -> Result<usize> {
    let ignore_cfg = IgnoreConfig {
      respect_gitignore: self.cfg.respect_gitignore,
      ignore_file: self.cfg.ignore_file.clone(),
      ignore_rule_li: self.cfg.ignore_rule_li.clone(),
    };
    let local_subspace = self.auth.local_subspace();
    let (indexed_li, updated_filter) = self
      .ctx
      .scan_local_tree(ignore_cfg, self.cfg.subdir.clone(), local_subspace)
      .await?;
    self.ignore_filter = updated_filter;

    let fresh_catalog =
      SyncCatalog::from_entry_li(indexed_li.into_iter().map(|item| item.entry).collect());

    let mut upsert_meta_li: Vec<SyncEntryMeta> = Vec::new();
    let mut small_push_li: Vec<CatalogEntry> = Vec::new();
    let mut large_push_map: HashMap<WillowPath, CatalogEntry> = HashMap::new();
    let mut changed_li: Vec<CatalogEntry> = Vec::new();

    for (path, fresh) in fresh_catalog.iter() {
      let changed = match self.ctx.catalog.get(path) {
        None => true,
        Some(prev) => {
          prev.tombstone
            || !prev.lengthy.is_complete()
            || prev.lengthy.entry.payload_digest != fresh.lengthy.entry.payload_digest
        }
      };
      if changed {
        let file_id = self.ctx.alloc_local_file_id(path);
        upsert_meta_li.push(fresh.to_sync_meta(file_id));
        if fresh.lengthy.entry.payload_len > 0 {
          if fresh.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
            small_push_li.push(fresh.clone());
          } else {
            large_push_map.insert(path.clone(), fresh.clone());
          }
        }
        let rel = path.as_rel().to_owned();
        self
          .ctx
          .baseline
          .set(rel, fresh.lengthy.entry.payload_digest);
        changed_li.push(fresh.clone());
      }
    }

    let ts_ns = now_ns();
    let deleted_li = detect_deleted_li(
      &self.ctx.catalog,
      &fresh_catalog,
      &self.ctx.baseline,
      local_subspace,
      ts_ns,
    );
    let mut tombstone_li: Vec<TombstoneMeta> = Vec::with_capacity(deleted_li.len());
    for del in deleted_li {
      let rel = del.lengthy.entry.path.as_rel();
      self.ctx.baseline.remove(rel);
      self.ctx.cache.remove(rel);
      tombstone_li.push(TombstoneMeta {
        subspace: local_subspace,
        path: del.lengthy.entry.path.clone(),
        timestamp: del.lengthy.entry.timestamp,
      });
      changed_li.push(del);
    }

    self.ctx.catalog.put_li(changed_li);

    let change_cnt = upsert_meta_li.len() + tombstone_li.len();
    if change_cnt == 0 {
      return Ok(0);
    }

    self.epoch += 1;
    self
      .ctx
      .send_frame(
        self.conn.handle(),
        self.ctrl_tx,
        &SyncFrame::NotifyDelta {
          epoch: self.epoch,
          upsert_li: upsert_meta_li,
          tombstone_li,
        },
      )
      .await?;

    if !small_push_li.is_empty() {
      self
        .ctx
        .stream_small_pack_batch_li(
          &self.conn,
          self.smooth_tx,
          &small_push_li,
          u32::try_from(self.epoch).unwrap_or(1),
        )
        .await?;
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    while !large_push_map.is_empty() && Instant::now() < deadline {
      let frame_li = match self
        .ctx
        .recv_frame_batch(self.conn.handle(), Duration::from_millis(100))
        .await
      {
        Ok(li) => li,
        Err(Error::Timeout) => continue,
        Err(err) => return Err(err),
      };
      for (_, frame) in frame_li {
        match frame {
          SyncFrame::GetSig {
            req_id,
            file_id,
            expected_root,
          } => {
            if let Some(path) = self.ctx.local_path_by_id(file_id).cloned()
              && let Some(entry) = large_push_map.get(&path)
              && entry.lengthy.entry.payload_digest == expected_root
            {
              self
                .ctx
                .send_chunk_sig(self.conn.handle(), self.ctrl_tx, req_id, file_id, entry)
                .await?;
            }
          }
          SyncFrame::ChunkNeed {
            req_id,
            file_id,
            selection,
            ..
          } => {
            if let Some(path) = self.ctx.local_path_by_id(file_id).cloned()
              && let Some(entry) = large_push_map.remove(&path)
            {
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
          _ => {}
        }
      }
    }

    self.ctx.save_local_state().await?;
    Ok(change_cnt)
  }

  /// Runs the watch loop for `duration`, debouncing at `watch_debounce_ms` and
  /// pushing incremental updates automatically.
  pub async fn watch_for(&mut self, duration: Duration) -> Result<usize> {
    let end = Instant::now() + duration;
    let step = Duration::from_millis(self.cfg.watch_debounce_ms.max(20));
    let mut total = 0usize;
    while Instant::now() < end {
      total += self.push_watch_delta().await?;
      let frame_li = self.ctx.try_recv_frame_batch(self.conn.handle())?;
      self.drive_frame_batch(frame_li).await?;
      sleep(step).await;
    }
    Ok(total)
  }
}
