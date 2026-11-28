use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  time::Instant,
};

use getrandom::fill as rand_fill;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_core::StreamClass;
use mpath_link::LinkAddr;
use mpath_qio::{QioMpConn, QioUdpLink};

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::SyncCatalog,
  engine::{
    SyncConfig,
    client::{decompress_manifest, map_remote_error},
    common::TransferCtx,
    session::{SubscriptionSession, insert_metadata_placeholder},
    tune_link_mtu, tune_loopback_mtu,
  },
  ignore::IgnoreConfig,
  model::{AreaSlice, Path as WillowPath},
  pipeline::ComputePool,
  proto::{PROTO_VERSION, SyncFrame, SyncMode},
  security::SessionKey,
  space::SyncScope,
};

impl<A: SyncAuth + 'static> SubscriptionSession<A> {
  /// Connects to `peer_addr_li`, authenticates, subscribes, and performs the
  /// initial metadata-first catalog sync (`available == 0` for unfetched files).
  pub async fn connect(peer_addr_li: Vec<LinkAddr>, mut cfg: SyncConfig, auth: A) -> Result<Self> {
    let peer_loopback = peer_addr_li
      .first()
      .and_then(|a| a.to_socket_addr().ok())
      .is_some_and(|peer| peer.ip().is_loopback());
    let jumbo = cfg.pin_cpu && peer_loopback;
    tune_loopback_mtu(&mut cfg.mp, jumbo);
    let bind_addr: SocketAddr = if peer_addr_li
      .first()
      .and_then(|a| a.to_socket_addr().ok())
      .is_some_and(|sa| sa.is_ipv6())
    {
      SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
    } else {
      SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
    };
    let link_li: Vec<QioUdpLink> = QioUdpLink::bind_pool(bind_addr, cfg.port_cnt.max(1))?
      .into_iter()
      .map(|link| tune_link_mtu(link, jumbo))
      .collect();
    let key = SessionKey::resolve(&cfg.session_key);
    let secure_li = link_li
      .into_iter()
      .map(|link| key.wrap_udp(link, true))
      .collect();
    let conn = QioMpConn::connect(secure_li, peer_addr_li, cfg.mp.clone())?;
    let started = Instant::now();
    let pool = ComputePool::with_policy(
      cfg.pin_cpu,
      cfg.worker_cnt,
      cfg.compression_level,
      cfg.compress_disabled,
    )?;
    let mut ctx = TransferCtx::init(cfg.root.clone(), pool, cfg.upload_limit_kbps).await?;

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

    ctx.catalog =
      SyncCatalog::from_entry_li(indexed_li.into_iter().map(|item| item.entry).collect());

    let scope_prefix = cfg.subdir.clone().unwrap_or_else(WillowPath::root);
    let scope = SyncScope::for_prefix(scope_prefix.clone(), None);

    // Handshake.
    let challenge_nonce = loop {
      let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
      let mut found = None;
      for (_, frame) in frame_li {
        if let SyncFrame::AuthChallenge { version, nonce, .. } = frame {
          if version != PROTO_VERSION {
            return Err(Error::Version(version));
          }
          found = Some(nonce);
          break;
        }
      }
      if let Some(n) = found {
        break n;
      }
    };

    let mut client_nonce = [0u8; 32];
    rand_fill(&mut client_nonce)?;
    let proof = auth.make_hello_proof(&challenge_nonce)?;
    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::HandshakeReq {
          version: PROTO_VERSION,
          subspace: local_subspace,
          client_nonce,
          proof,
          scope_prefix,
          mode: SyncMode::Subscribe,
          conflict_policy: cfg.conflict_policy,
        },
      )
      .await?;

    let peer_subspace = loop {
      let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
      let mut verified = None;
      for (_, frame) in frame_li {
        if let SyncFrame::HandshakeAck {
          accepted,
          server_subspace,
          server_proof,
          ..
        } = frame
        {
          if !accepted {
            return Err(Error::Auth);
          }
          let _ = auth.verify_peer(&client_nonce, server_subspace, &server_proof)?;
          verified = Some(server_subspace);
          break;
        }
      }
      if let Some(sub) = verified {
        break sub;
      }
    };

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
