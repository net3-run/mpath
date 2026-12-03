use std::time::Instant;

use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_core::StreamClass;
use mpath_link::LinkAddr;

use crate::{
  Result,
  auth::SyncAuth,
  engine::{
    SyncConfig,
    client::{decompress_manifest, map_remote_error},
    common::{TransferCtx, ctx::ClientHandshakeReq},
    connect_client_conn,
    session::{SubscriptionSession, insert_metadata_placeholder},
  },
  ignore::IgnoreConfig,
  model::{AreaSlice, Path as WillowPath},
  pipeline::ComputePool,
  proto::{SyncFrame, SyncMode},
  space::SyncScope,
};

impl<A: SyncAuth + 'static> SubscriptionSession<A> {
  /// Connects to `peer_addr_li`, authenticates, subscribes, and performs the
  /// initial metadata-first catalog sync (`available == 0` for unfetched files).
  pub async fn connect(peer_addr_li: Vec<LinkAddr>, mut cfg: SyncConfig, auth: A) -> Result<Self> {
    let conn = connect_client_conn(peer_addr_li, &mut cfg)?;
    let started = Instant::now();
    let pool = ComputePool::with_policy(
      cfg.pin_cpu,
      cfg.worker_cnt,
      cfg.compression_level,
      cfg.compress_disabled,
    )?;
    let mut ctx =
      TransferCtx::init(cfg.root.clone(), pool, cfg.upload_limit_kbps, cfg.dry_run).await?;
    // A full-tree subscription may reuse the warm checkpoint; a scoped one
    // must not overwrite it with a partial view.
    ctx.adopt_warm_catalog(cfg.subdir.is_none());

    conn.wait_established(cfg.io_timeout).await?;
    let handle = conn.handle();
    handle.switch_cc(cfg.cc_mode).await?;

    let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
    let smooth_tx = handle.open_stream(StreamClass::Smooth, false).await?;

    let ignore_cfg = IgnoreConfig {
      respect_gitignore: cfg.respect_gitignore,
      ignore_file: cfg.ignore_file.clone(),
      ignore_rule_li: cfg.ignore_rule_li.clone(),
    };
    let local_subspace = auth.local_subspace();

    let (indexed_li, ignore_filter) = ctx
      .scan_local_tree(ignore_cfg, cfg.subdir.clone(), local_subspace)
      .await?;

    ctx.merge_scanned_catalog(indexed_li.into_iter().map(|item| item.entry).collect());

    let scope_prefix = cfg.subdir.clone().unwrap_or_else(WillowPath::root);
    let scope = SyncScope::for_prefix(scope_prefix.clone(), None);

    // Handshake.
    let peer_subspace = ctx
      .client_handshake(
        handle,
        ctrl_tx,
        &auth,
        ClientHandshakeReq {
          scope_prefix: &scope_prefix,
          mode: SyncMode::Subscribe,
          conflict_policy: cfg.conflict_policy,
          io_timeout: cfg.io_timeout,
        },
      )
      .await?;

    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::Subscribe {
          area: scope.area.clone(),
          mode: SyncMode::Subscribe,
          epoch: 1,
          rule_li: cfg.rule_li.clone(),
        },
      )
      .await?;

    // Metadata-first catalog fetch on StreamClass::Control (`available = 0` for remote-only).
    let root_slice = AreaSlice::from_area(&scope.area);
    let root_sum = ctx.catalog.summarise_slice(&root_slice);
    let mut next_rbsr_id = 1u32;
    let init_id = next_rbsr_id;
    next_rbsr_id += 1;
    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::RbsrRangeReq {
          req_id: init_id,
          slice: root_slice,
          summary: root_sum,
        },
      )
      .await?;

    let mut pending_rbsr_cnt = 1usize;
    while pending_rbsr_cnt > 0 {
      let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
      for (_, frame) in frame_li {
        match frame {
          SyncFrame::ManifestBatch {
            comp_type, payload, ..
          } => {
            ctx.counter.record_codec(comp_type, payload.len());
            let meta_li = decompress_manifest(&mut ctx.pool, comp_type, payload).await?;
            for meta in meta_li {
              insert_metadata_placeholder(&scope, &ignore_filter, &mut ctx, meta);
            }
          }
          SyncFrame::RbsrRangeResp {
            matched,
            subslice_li,
            ..
          } => {
            pending_rbsr_cnt = pending_rbsr_cnt.saturating_sub(1);
            if !matched {
              for (subslice, remote_sum) in subslice_li {
                let local_sum = ctx.catalog.summarise_slice(&subslice);
                if local_sum != remote_sum {
                  let rid = next_rbsr_id;
                  next_rbsr_id = next_rbsr_id.wrapping_add(1);
                  pending_rbsr_cnt += 1;
                  ctx
                    .send_frame(
                      handle,
                      ctrl_tx,
                      &SyncFrame::RbsrRangeReq {
                        req_id: rid,
                        slice: subslice,
                        summary: local_sum,
                      },
                    )
                    .await?;
                }
              }
            }
          }
          SyncFrame::ErrorMsg { code, message } => {
            return Err(map_remote_error(code, message));
          }
          _ => {}
        }
      }
    }

    Ok(Self {
      conn,
      ctx,
      cfg,
      auth,
      scope,
      ignore_filter,
      ctrl_tx,
      smooth_tx,
      started,
      epoch: 1,
      next_req_id: 100,
      active_req_map: HashMap::new(),
      pending_small_set: HashSet::new(),
      pending_sig_map: HashMap::new(),
      peer_subspace,
    })
  }
}
