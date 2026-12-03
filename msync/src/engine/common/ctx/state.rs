//! TransferCtx state methods.

use super::*;

impl TransferCtx {
  /// Adopts the warm `.msync/catalog.bin` checkpoint for this session.
  ///
  /// Only a full-tree session may reuse and rewrite the checkpoint: a scoped
  /// (`subdir`) or watch session holds a partial or peer-acknowledged view that
  /// would otherwise overwrite the whole-tree snapshot.
  pub fn adopt_warm_catalog(&mut self, full_tree: bool) {
    self.persist_catalog = full_tree;
    if full_tree {
      self.catalog = mem::take(&mut self.warm_catalog);
    }
  }

  /// Folds the fresh local scan into the session catalog.
  ///
  /// A warm catalog keeps every entry that still matches the scan without
  /// reindexing; a cold one just absorbs the scan. Changed and vanished paths
  /// are journaled so the next save trims the checkpoint.
  pub fn merge_scanned_catalog(&mut self, entry_li: Vec<CatalogEntry>) {
    let merge = self.catalog.merge_scan(entry_li);
    log::debug!(
      "catalog scan merge: reused {}, added {}, dropped {}",
      merge.reused_cnt,
      merge.added_cnt,
      merge.dropped_cnt
    );
  }

  /// Persists `ChunkCache`, `BaselineMap`, and the whole-tree catalog.
  ///
  /// Acquires the writer lock on first use so a competing writer fails here
  /// instead of silently overwriting this session's cache.
  pub async fn save_local_state(&self) -> Result<()> {
    self.cache.ensure_state_lock(&self.root)?;
    let catalog = self.persist_catalog.then_some(&self.catalog);
    save_local_state(&self.root, &self.cache, &self.baseline, catalog).await
  }

  /// Saves state and records a clean shutdown so the next session can skip the
  /// full crash-orphan sweep.
  pub async fn finish_local_state(&self) -> Result<()> {
    self.save_local_state().await?;
    self.mark_clean_shutdown()
  }

  /// Records a clean shutdown without rewriting unchanged state.
  ///
  /// Skipped when the root has no `.msync/` yet: a session that never wrote
  /// state must not create it (dry runs and untouched destinations stay clean).
  pub fn mark_clean_shutdown(&self) -> Result<()> {
    if !self.root.join(STATE_DIR).is_dir() {
      return Ok(());
    }
    ChunkCache::mark_clean_shutdown(&self.root)
  }
}
