use std::{
  cell::RefCell,
  future::{Future, poll_fn},
  task::Poll,
  time::{Duration, Instant},
};

use mpath_link::{AsyncLink, LinkAddr, LinkKind, OwnedBuf};

use crate::{
  coord::{PunchContext, PunchedPath},
  error::{Error, Result},
  host::{Either, PunchHost, PunchSignal, select2},
  packet::{PunchPacket, PunchProbeKind},
};

/// Returns true when two endpoint addresses share a compatible IP address family.
#[must_use]
pub const fn same_ip_family(a: LinkAddr, b: LinkAddr) -> bool {
  match (a.kind, b.kind) {
    (LinkKind::UdpV4 | LinkKind::TcpV4, LinkKind::UdpV4 | LinkKind::TcpV4) => true,
    (LinkKind::UdpV6 | LinkKind::TcpV6, LinkKind::UdpV6 | LinkKind::TcpV6) => true,
    (LinkKind::UdpDual | LinkKind::TcpDual, _) | (_, LinkKind::UdpDual | LinkKind::TcpDual) => {
      a.kind.is_udp() == b.kind.is_udp()
    }
    _ => a.kind as u8 == b.kind as u8,
  }
}

/// Tuning parameters for shared concurrent UDP multi-port punching.
#[derive(Clone, Copy, Debug)]
pub struct UdpProbeCfg {
  pub target_cnt: usize,
  pub burst_interval: Duration,
  pub partial_grace: Duration,
  pub ping_per_tick: usize,
}

impl Default for UdpProbeCfg {
  fn default() -> Self {
    Self {
      target_cnt: 1,
      burst_interval: Duration::from_millis(25),
      partial_grace: Duration::from_millis(150),
      ping_per_tick: 8,
    }
  }
}

/// Runs bidirectional UDP hole punching concurrently over `link_li` toward `dst_li`,
/// keeping matching socket handles intact for zero-fd handoff.
pub async fn probe_udp_links<H, S>(
  ctx: &PunchContext<'_, H, S>,
  link_li: &mut Vec<H::Link>,
  dst_li: &[LinkAddr],
  cfg: UdpProbeCfg,
) -> Result<Vec<PunchedPath<H::Link>>>
where
  H: PunchHost,
  S: PunchSignal,
{
  if link_li.is_empty() || dst_li.is_empty() {
    return Err(Error::NoCandidate);
  }
  let target_cnt = cfg.target_cnt.max(1).min(link_li.len());
  let start = ctx.host.now();
  let matched_li: RefCell<Vec<(usize, LinkAddr, Duration)>> = RefCell::new(Vec::new());
  let done_mask: RefCell<Vec<bool>> = RefCell::new(vec![false; link_li.len()]);

  let rx_fut = drive_rx(ctx, link_li, target_cnt, start, &matched_li, &done_mask);
  let tx_fut = drive_tx(ctx, link_li, dst_li, cfg, &matched_li, &done_mask);
  let timeout_fut = ctx.host.sleep(ctx.timeout);

  // Race `select2(rx, tx)` against the overall punch timeout; once at least one
  // path succeeds and partial_grace expires, tx exits cleanly too.
  match select2(select2(rx_fut, tx_fut), timeout_fut).await {
    Either::Left(Either::Left(res)) => res?,
    Either::Left(Either::Right(())) | Either::Right(()) => {}
  }

  let mut hits = matched_li.into_inner();
  if hits.is_empty() {
    return Err(Error::Timeout);
  }
  hits.sort_by_key(|&(idx, ..)| idx);
  hits.dedup_by_key(|hit| hit.0);

  // Extract in descending index order so `swap_remove` never shifts lower indices.
  let mut out = Vec::with_capacity(hits.len());
  for (idx, remote, rtt) in hits.into_iter().rev() {
    if idx < link_li.len() {
      let link = link_li.swap_remove(idx);
      out.push(PunchedPath { link, remote, rtt });
    }
  }
  out.reverse();
  Ok(out)
}

async fn drive_rx<H, S>(
  ctx: &PunchContext<'_, H, S>,
  link_li: &[H::Link],
  target_cnt: usize,
  start: Instant,
  matched_li: &RefCell<Vec<(usize, LinkAddr, Duration)>>,
  done_mask: &RefCell<Vec<bool>>,
) -> Result<()>
where
  H: PunchHost,
  S: PunchSignal,
{
  // One concrete receive future per socket, boxed exactly once. Each slot is
  // re-armed in place via `Pin::set`, so steady-state packet handling performs
  // no heap allocation and no dynamic dispatch.
  let mut fut_li = Vec::with_capacity(link_li.len());
  let mut armed_li = Vec::with_capacity(link_li.len());
  for link in link_li {
    let buf = ctx.host.alloc_buf();
    fut_li.push(Box::pin(link.recv_from(buf)));
    armed_li.push(true);
  }
  let mut pong_buf = ctx.host.alloc_buf();
  let local_nonce = ctx.local.nonce;

  while matched_li.borrow().len() < target_cnt {
    let completed = poll_fn(|cx| {
      for (idx, fut) in fut_li.iter_mut().enumerate() {
        if !armed_li[idx] {
          continue;
        }
        if let Poll::Ready(res) = fut.as_mut().poll(cx) {
          armed_li[idx] = false;
          return Poll::Ready(Some((idx, res)));
        }
      }
      if armed_li.iter().all(|armed| !*armed) {
        return Poll::Ready(None);
      }
      Poll::Pending
    })
    .await;

    let Some((idx, (res, buf))) = completed else {
      break;
    };

    if let Ok((len, src)) = res
      && let Some(pkt) = ctx.match_probe(&buf.as_slice()[..len], None)
      && pkt.sender_nonce != local_nonce
    {
      ctx.host.recycle_buf(buf);
      // Confirm bidirectional hole opening: Ping receives 3 Pong bursts, Pong receives 1.
      let burst_cnt = match pkt.kind {
        PunchProbeKind::Ping => 3,
        PunchProbeKind::Pong => 1,
      };
      let pong = pkt.pong(local_nonce);
      for _ in 0..burst_cnt {
        if ctx.fill_probe_buf(&mut pong_buf, &pong).is_ok() {
          let (_, ret) = link_li[idx].send_to(&src, pong_buf).await;
          pong_buf = ret;
        }
      }
      let rtt = ctx.host.now().saturating_duration_since(start);
      done_mask.borrow_mut()[idx] = true;
      matched_li.borrow_mut().push((idx, src, rtt));
      continue;
    }

    // Re-arm the same socket without closing or reallocating.
    if !done_mask.borrow()[idx] {
      fut_li[idx].as_mut().set(link_li[idx].recv_from(buf));
      armed_li[idx] = true;
    } else {
      ctx.host.recycle_buf(buf);
    }
  }
  ctx.host.recycle_buf(pong_buf);
  Ok(())
}

async fn drive_tx<H, S>(
  ctx: &PunchContext<'_, H, S>,
  link_li: &[H::Link],
  dst_li: &[LinkAddr],
  cfg: UdpProbeCfg,
  matched_li: &RefCell<Vec<(usize, LinkAddr, Duration)>>,
  done_mask: &RefCell<Vec<bool>>,
) where
  H: PunchHost,
  S: PunchSignal,
{
  // Only two address families exist, so keep one shared slice per family
  // instead of cloning the full destination list for every socket.
  let v4_li: Vec<LinkAddr> = dst_li
    .iter()
    .copied()
    .filter(|d| matches!(d.kind, LinkKind::UdpV4 | LinkKind::TcpV4) || d.is_v4_mapped())
    .collect();
  let v6_li: Vec<LinkAddr> = dst_li
    .iter()
    .copied()
    .filter(|d| matches!(d.kind, LinkKind::UdpV6 | LinkKind::TcpV6) && !d.is_v4_mapped())
    .collect();
  if v4_li.is_empty() && v6_li.is_empty() {
    return;
  }

  let mut seq = 0u32;
  let mut cursor = 0usize;
  let mut first_hit_at: Option<Instant> = None;
  let mut tx_buf = ctx.host.alloc_buf();

  loop {
    let hit_cnt = matched_li.borrow().len();
    if hit_cnt >= cfg.target_cnt {
      ctx.host.recycle_buf(tx_buf);
      return;
    }
    if hit_cnt > 0 {
      let at = *first_hit_at.get_or_insert_with(|| ctx.host.now());
      if ctx.host.now().saturating_duration_since(at) >= cfg.partial_grace {
        ctx.host.recycle_buf(tx_buf);
        return;
      }
    }

    for (idx, link) in link_li.iter().enumerate() {
      if done_mask.borrow()[idx] {
        continue;
      }
      let local = link.meta().local;
      let use_v4 = matches!(local.kind, LinkKind::UdpV4 | LinkKind::TcpV4) || local.is_v4_mapped();
      let link_dst_li: &[LinkAddr] = if use_v4 { &v4_li } else { &v6_li };
      if link_dst_li.is_empty() {
        continue;
      }
      // Always emit a full tick: with one destination this becomes a deliberate
      // multi-packet burst, and with many destinations it rotates through them.
      let step_cnt = cfg.ping_per_tick.max(1);
      for off in 0..step_cnt {
        let dst = link_dst_li[(cursor + idx + off) % link_dst_li.len()];
        seq = seq.wrapping_add(1);
        let pkt = PunchPacket::ping(ctx.session_token, ctx.local.nonce, seq);
        if ctx.fill_probe_buf(&mut tx_buf, &pkt).is_ok() {
          // Non-blocking fast path: a burst must not serialize one await per
          // candidate port. Fall back to the async send only on backpressure.
          match link.try_send_to(&dst, tx_buf.as_slice()) {
            Some(Ok(_)) => {}
            Some(Err(err)) if !err.is_would_block() => {}
            Some(Err(_)) | None => {
              let (_, returned) = link.send_to(&dst, tx_buf).await;
              tx_buf = returned;
            }
          }
        }
      }
    }
    cursor = cursor.wrapping_add(cfg.ping_per_tick.max(1));
    ctx.host.sleep(cfg.burst_interval).await;
  }
}
