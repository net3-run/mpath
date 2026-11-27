use std::mem;

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};

use crate::{
  Result,
  catalog::CatalogEntry,
  chunk::{FileChunkIndex, SMALL_FILE_MAX, empty_chunk_li},
  engine::{
    SyncConfig,
    common::{TransferCtx, now_ns, random_nonce},
  },
  model::{AreaSlice, Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    async_read_file, async_remove_optional, async_write_atomic, is_valid_sync_rel, set_file_mtime,
  },
  proto::{SyncEntryMeta, SyncMode},
  space::{ConflictOutcome, SyncScope, rel_to_fs_path, resolve_entry, willow_to_rel_path},
};

pub(crate) struct SyncPlan {
  pub pull_small_li: Vec<CatalogEntry>,
  pub pull_large_li: Vec<CatalogEntry>,
  pub push_meta_li: Vec<SyncEntryMeta>,
  pub push_small_li: Vec<CatalogEntry>,
  pub push_large_map: HashMap<WillowPath, CatalogEntry>,
  pub conflict_remap: HashMap<WillowPath, String>,
  pub conflict_extra_push: Vec<(WillowPath, String)>,
  pub planned_push_li: Vec<String>,
  pub planned_pull_li: Vec<String>,
  pub planned_delete_li: Vec<String>,
}

impl SyncPlan {
  fn new() -> Self {
    Self {
      pull_small_li: Vec::new(),
      pull_large_li: Vec::new(),
      push_meta_li: Vec::new(),
      push_small_li: Vec::new(),
      push_large_map: HashMap::new(),
      conflict_remap: HashMap::new(),
      conflict_extra_push: Vec::new(),
      planned_push_li: Vec::new(),
      planned_pull_li: Vec::new(),
      planned_delete_li: Vec::new(),
    }
  }

  fn queue_push(&mut self, entry: CatalogEntry) {
    let rel = willow_to_rel_path(&entry.lengthy.entry.path);
    if entry.tombstone {
      self.planned_delete_li.push(rel);
    } else {
      self.planned_push_li.push(rel);
    }
    queue_push_entry(
      entry,
      &mut self.push_meta_li,
      &mut self.push_small_li,
      &mut self.push_large_map,
    );
  }

  /// Sums the logical payload bytes scheduled across pull and push entries.
  #[must_use]
  pub(crate) fn planned_byte_cnt(&self) -> u64 {
    let sum_entries = |li: &[CatalogEntry]| -> u64 {
      li.iter()
        .map(|entry| entry.lengthy.entry.payload_len)
        .fold(0u64, u64::saturating_add)
    };
    let push_large: u64 = self
      .push_large_map
      .values()
      .map(|entry| entry.lengthy.entry.payload_len)
      .fold(0u64, u64::saturating_add);
    sum_entries(&self.pull_small_li)
      .saturating_add(sum_entries(&self.pull_large_li))
      .saturating_add(sum_entries(&self.push_small_li))
      .saturating_add(push_large)
  }
}

pub(crate) async fn plan_sync(
  ctx: &mut TransferCtx,
  cfg: &SyncConfig,
  scope: &SyncScope,
  local_subspace: SubspaceId,
  all_matched: bool,
  mismatched_leaf_li: &[AreaSlice],
) -> Result<SyncPlan> {
  let mut plan = SyncPlan::new();
  if all_matched {
    return Ok(plan);
  }

  let remote_map = mem::take(&mut ctx.remote_meta_map);
  let res = resolve_remote_map(ctx, cfg, &remote_map, &mut plan).await;
  ctx.remote_meta_map = remote_map;
  res?;

  if cfg.mode != SyncMode::Pull {
    let mut pushed_set = HashSet::new();
    for slice in mismatched_leaf_li {
      for local in ctx.catalog.slice_entry_li(slice) {
        let path = local.lengthy.entry.path.clone();
        if !ctx.remote_meta_map.contains_key(&path)
          && scope.includes_path(&path)
          && pushed_set.insert(path)
        {
          plan.queue_push(local);
        }
      }
    }
  } else if cfg.delete {
    let mut delete_set = HashSet::new();
    let ts_ns = now_ns();
    for slice in mismatched_leaf_li {
      for local in ctx.catalog.slice_entry_li(slice) {
        let path = local.lengthy.entry.path.clone();
        if !local.tombstone
          && !ctx.remote_meta_map.contains_key(&path)
          && scope.includes_path(&path)
          && delete_set.insert(path.clone())
        {
          let rel = willow_to_rel_path(&path);
          if is_valid_sync_rel(&rel) && !ctx.is_ignored_rel(&rel) {
            plan.planned_delete_li.push(rel.clone());
            if !cfg.dry_run {
              let fs_path = rel_to_fs_path(&ctx.root, &rel)?;
              async_remove_optional(&fs_path).await?;
              ctx.baseline.remove(&rel);
              ctx.cache.remove(&rel);
            }
          }
          if !cfg.dry_run {
            let entry = Entry::new(
              local_subspace,
              path,
              Timestamp::new(ts_ns),
              0,
              PayloadDigest::ZERO,
            );
            ctx.catalog.put(CatalogEntry::tombstone_entry(entry));
          }
        }
      }
    }
  }

  Ok(plan)
}

/// Resolves every remote entry against the local catalog/baseline, queueing pulls,
/// pushes, and conflict remaps into `plan`.
async fn resolve_remote_map(
  ctx: &mut TransferCtx,
  cfg: &SyncConfig,
  remote_map: &HashMap<WillowPath, CatalogEntry>,
  plan: &mut SyncPlan,
) -> Result<()> {
  for (path, remote) in remote_map {
    let rel = willow_to_rel_path(path);
    if ctx.is_ignored_rel(&rel) {
      continue;
    }
    let outcome = resolve_entry(
      ctx.catalog.get(path),
      remote,
      ctx.baseline.get(&rel),
      cfg.conflict_policy,
    );
    match outcome {
      ConflictOutcome::Equal => {
        if !remote.tombstone {
          ctx.baseline.set(rel, remote.lengthy.entry.payload_digest);
        }
      }
      ConflictOutcome::KeepLocal => {
        if cfg.mode != SyncMode::Pull
          && let Some(local) = ctx.catalog.get(path).cloned()
        {
          plan.queue_push(local);
        }
      }
      ConflictOutcome::TakeRemote => {
        if cfg.mode != SyncMode::Push {
          apply_or_queue_remote_pull(ctx, cfg.dry_run, remote, &rel, plan).await?;
        }
      }
      ConflictOutcome::ConflictKeepBoth {
        conflict_rel_path,
        local_wins,
      } => {
        ctx.counter.conflict_cnt += 1;
        if cfg.mode == SyncMode::Pull {
          apply_or_queue_remote_pull(ctx, cfg.dry_run, remote, &rel, plan).await?;
        } else if cfg.mode == SyncMode::Bidi {
          if local_wins {
            if let Some(local) = ctx.catalog.get(path).cloned() {
              plan.queue_push(local);
            }
            plan
              .conflict_remap
              .insert(path.clone(), conflict_rel_path.clone());
            plan
              .conflict_extra_push
              .push((path.clone(), conflict_rel_path));
            plan.planned_pull_li.push(rel.clone());
            queue_pull_entry(remote, &mut plan.pull_small_li, &mut plan.pull_large_li);
          } else if cfg.dry_run {
            plan.planned_push_li.push(conflict_rel_path);
            plan.planned_pull_li.push(rel.clone());
          } else {
            let local_fs = rel_to_fs_path(&ctx.root, &rel)?;
            let data = async_read_file(&local_fs).await?;
            async_write_atomic(
              &ctx.root,
              &conflict_rel_path,
              Bytes::from(data),
              random_nonce()?,
            )
            .await?;
            if let Some(local) = ctx.catalog.get(path).cloned() {
              let conflict_willow = WillowPath::parse(&conflict_rel_path)?;
              let mut conflict_entry = local;
              conflict_entry.lengthy.entry.path = conflict_willow;
              ctx.catalog.put(conflict_entry.clone());
              ctx.baseline.set(
                conflict_rel_path,
                conflict_entry.lengthy.entry.payload_digest,
              );
              plan.queue_push(conflict_entry);
            }
            apply_or_queue_remote_pull(ctx, cfg.dry_run, remote, &rel, plan).await?;
          }
        } else if let Some(local) = ctx.catalog.get(path).cloned() {
          plan.queue_push(local);
        }
      }
    }
  }
  Ok(())
}

pub(crate) fn queue_push_entry(
  entry: CatalogEntry,
  push_meta_li: &mut Vec<SyncEntryMeta>,
  push_small_li: &mut Vec<CatalogEntry>,
  push_large_map: &mut HashMap<WillowPath, CatalogEntry>,
) {
  push_meta_li.push(entry.to_sync_meta());
  if entry.tombstone || entry.lengthy.entry.payload_len == 0 {
    return;
  }
  if entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
    push_small_li.push(entry);
  } else {
    push_large_map.insert(entry.lengthy.entry.path.clone(), entry);
  }
}

fn queue_pull_entry(
  remote: &CatalogEntry,
  pull_small_li: &mut Vec<CatalogEntry>,
  pull_large_li: &mut Vec<CatalogEntry>,
) {
  if remote.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
    pull_small_li.push(remote.clone());
  } else {
    pull_large_li.push(remote.clone());
  }
}

async fn apply_or_queue_remote_pull(
  ctx: &mut TransferCtx,
  dry_run: bool,
  remote: &CatalogEntry,
  rel: &str,
  plan: &mut SyncPlan,
) -> Result<()> {
  if remote.tombstone {
    plan.planned_delete_li.push(rel.to_owned());
    if !dry_run {
      let fs_path = rel_to_fs_path(&ctx.root, rel)?;
      async_remove_optional(&fs_path).await?;
      ctx.baseline.remove(rel);
      ctx.cache.remove(rel);
      ctx.catalog.put(remote.clone());
    }
    return Ok(());
  }
  plan.planned_pull_li.push(rel.to_owned());
  if dry_run {
    return Ok(());
  }
  if remote.lengthy.entry.payload_len == 0 {
    async_write_atomic(&ctx.root, rel, Bytes::new(), random_nonce()?).await?;
    let fs_path = rel_to_fs_path(&ctx.root, rel)?;
    set_file_mtime(&fs_path, remote.lengthy.entry.timestamp.as_u64()).await?;
    let mut complete = remote.clone();
    complete.lengthy.set_available(0);
    ctx.catalog.put(complete);
    ctx
      .baseline
      .set(rel.to_owned(), remote.lengthy.entry.payload_digest);
    ctx.cache.upsert(
      rel.to_owned(),
      FileChunkIndex {
        mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
        size: 0,
        root_digest: remote.lengthy.entry.payload_digest,
        chunk_li: empty_chunk_li(),
      },
    );
    return Ok(());
  }
  queue_pull_entry(remote, &mut plan.pull_small_li, &mut plan.pull_large_li);
  Ok(())
}
