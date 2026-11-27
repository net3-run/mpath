use std::{
  cell::{Cell, RefCell},
  mem::take,
  net::{IpAddr, SocketAddr},
  pin::pin,
  rc::Rc,
  time::{Duration, Instant},
};

use mpath_link::{AsyncLink, LinkAddr};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink};
use mpath_punch::{
  DualStackProfile, Either, PUNCH_PKT_LEN, PunchPacket, PunchProbeKind, PunchedPath, select2,
};
use mpath_qio::{LocalSlabPool, QioLink, QioMpMux, QioUdpLink, SlabPage, dial_mux_tcp};
use qio::{
  spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
};

use crate::{
  Error, Result,
  pool::{PreparedDualPunch, bind_multi_lane_udp_pool, prepare_dual_stack_punch},
};

const PROBE_INTERVAL: Duration = Duration::from_millis(25);
const PARTIAL_GRACE: Duration = Duration::from_millis(120);
const CLIENT_NONCE: u64 = 2;
const SERVER_NONCE: u64 = 1;

fn extract_cand_addrs(prof: &DualStackProfile) -> Vec<LinkAddr> {
  let mut out = Vec::new();
  for profile in [&prof.v4, &prof.v6, &prof.private_v4, &prof.private_v6]
    .into_iter()
    .flatten()
  {
    for c in &profile.candidate_li {
      if c.addr.port_hint != 0 && !out.contains(&c.addr) {
        out.push(c.addr);
      }
    }
  }
  out
}

/// Fires outbound obfuscated `PunchPacket::Ping` bursts from [`QioMpMux`] to all client candidates
/// so cone/symmetric NATs open return pinholes immediately.
pub fn daemon_spray_obfs_punch(mux: &QioMpMux, session_id: u64, client_prof: &DualStackProfile) {
  let dst_li = extract_cand_addrs(client_prof);
  if dst_li.is_empty() {
    return;
  }
  let udp_cnt = mux.udp_port_li().len();
  let mut seq = 0u32;
  for udp_idx in 0..udp_cnt {
    for &dst in &dst_li {
      seq = seq.wrapping_add(1);
      let pkt = PunchPacket::ping(session_id, SERVER_NONCE, seq);
      let _ = mux.send_punch(session_id, udp_idx, dst, pkt);
    }
  }
}

/// Probes obfuscated UDP reachability across `link_li` towards `dst_li`.
///
/// Wraps every punched socket into `ObfsLink<QioLink, SlabPage>` (with `dir_client`)
/// and recycles cleanly on first punch + short `PARTIAL_GRACE`.
pub async fn probe_obfs_udp(
  link_li: Vec<QioUdpLink>,
  dst_li: &[LinkAddr],
  key: ObfsKey,
  dir_client: bool,
  dur: Duration,
  target_cnt: usize,
) -> Vec<PunchedPath<ObfsLink<QioLink, SlabPage>>> {
  if link_li.is_empty() || dst_li.is_empty() || target_cnt == 0 {
    return Vec::new();
  }
  let sid = key.session_id();
  let stop = Rc::new(AbortSource::new());
  let notify = Rc::new(Notify::new());
  let found_li = Rc::new(RefCell::new(Vec::new()));
  let pending = Rc::new(Cell::new(link_li.len()));
  let dst_rc = Rc::new(dst_li.to_vec());

  for (idx, link) in link_li.into_iter().enumerate() {
    let stop_c = Rc::clone(&stop);
    let wake_c = Rc::clone(&notify);
    let found_c = Rc::clone(&found_li);
    let pending_c = Rc::clone(&pending);
    let dst_c = Rc::clone(&dst_rc);
    spawn_local(async move {
      let matched = probe_one_udp_link(&link, &dst_c, key, sid, dir_client, idx, &stop_c).await;
      if let Some((remote, rtt)) = matched {
        found_c.borrow_mut().push(PunchedPath {
          link: ObfsLink::new(QioLink::Udp(link), key, dir_client),
          remote,
          rtt,
        });
      }
      pending_c.set(pending_c.get().saturating_sub(1));
      wake_c.notify_one();
    })
    .detach();
  }

  let deadline = Instant::now() + dur;
  let mut grace_deadline: Option<Instant> = None;
  loop {
    let cur_len = found_li.borrow().len();
    let rem_cnt = pending.get();
    if cur_len >= target_cnt || (rem_cnt == 0 && cur_len > 0) || rem_cnt == 0 {
      break;
    }
    if cur_len > 0 && grace_deadline.is_none() {
      grace_deadline = Some(Instant::now() + PARTIAL_GRACE);
    }
    let now = Instant::now();
    let limit = grace_deadline.map_or(deadline, |g| g.min(deadline));
    if now >= limit {
      break;
    }
    let _ = timeout(limit.saturating_duration_since(now), notify.notified()).await;
  }
  stop.abort();
  let mut out = found_li.borrow_mut();
  take(&mut *out)
}

async fn probe_one_udp_link(
  link: &QioUdpLink,
  dst_li: &[LinkAddr],
  key: ObfsKey,
  sid: u64,
  dir_client: bool,
  idx: usize,
  stop: &AbortSource,
) -> Option<(LinkAddr, Duration)> {
  let pool = LocalSlabPool::new(4);
  let mut stop_fut = pin!(stop.aborted());
  let mut tx_ctr = (idx as u64).saturating_mul(10_000);
  let mut seq = 1u32;
  let started = Instant::now();

  let link_sa = link.local().to_socket_addr().ok()?;
  let compat_dst_li: Vec<LinkAddr> = dst_li
    .iter()
    .copied()
    .filter(|dst| {
      dst
        .to_socket_addr()
        .is_ok_and(|sa| sa.is_ipv6() == link_sa.is_ipv6())
    })
    .collect();
  if compat_dst_li.is_empty() {
    return None;
  }

  loop {
    for &dst in &compat_dst_li {
      let ping = PunchPacket::ping(sid, CLIENT_NONCE, seq);
      seq = seq.wrapping_add(1);
      let mut raw = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
      if ping.encode_to(&mut raw[OBFS_HDR_LEN..]).is_ok()
        && let Ok(n) = key.seal_in_place(dir_client, tx_ctr, &mut raw, PUNCH_PKT_LEN)
      {
        tx_ctr = tx_ctr.wrapping_add(1);
        if link.try_send_to(&dst, &raw[..n]).is_none()
          && let Some(mut page) = pool.take_for(n)
        {
          page.copy_from(&raw[..n]);
          let (_, ret) = link.send_to(&dst, page).await;
          pool.put(ret);
        }
      }
    }

    let wait_until = Instant::now() + PROBE_INTERVAL;
    loop {
      let rem = wait_until.saturating_duration_since(Instant::now());
      if rem.is_zero() {
        break;
      }
      let page = pool.take_for(256)?;
      let rx = timeout(rem, link.recv_from(page));
      match select2(stop_fut.as_mut(), rx).await {
        Either::Left(()) => return None,
        Either::Right(Err(_)) => break,
        Either::Right(Ok((res, mut page))) => match res {
          Ok((n, src)) => {
            page.truncate(n);
            let matched = if ObfsKey::peek_session_id(page.as_slice()) == Some(sid)
              && let Ok(plain) = key.open_in_place(page.as_mut_slice())
              && let Ok(pkt) = PunchPacket::decode_verify(plain)
            {
              matches!(pkt.kind, PunchProbeKind::Ping | PunchProbeKind::Pong)
            } else {
              false
            };
            pool.put(page);
            if matched {
              log::debug!("obfs udp punched path remote={src:?}");
              return Some((src, Instant::now().saturating_duration_since(started)));
            }
          }
          Err(err) if err.is_would_block() => {
            pool.put(page);
            sleep(Duration::from_millis(2)).await;
          }
          Err(_) => {
            pool.put(page);
            return None;
          }
        },
      }
    }
  }
}

/// Client-side obfuscated bootstrap for `bbb` reusing an already-prepared socket pool
/// (`prep`) so previously punched NAT pinholes are preserved.
pub async fn boot_bbb_client_with_prep(
  prep: PreparedDualPunch,
  udp_port_cnt: usize,
  tcp_only: bool,
  remote_prof: &DualStackProfile,
  server_tcp_addr: Option<SocketAddr>,
  key: ObfsKey,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<ObfsLink<QioLink, SlabPage>>>> {
  if !tcp_only {
    let mut dst_li = extract_cand_addrs(remote_prof);
    if dst_li.is_empty()
      && let Some(sa) = server_tcp_addr
    {
      let _ = sa;
    }
    let mut all_udp = Vec::new();
    all_udp.extend(prep.pub_v4_li);
    all_udp.extend(prep.pub_v6_li);
    all_udp.extend(prep.priv_v4_li);
    all_udp.extend(prep.priv_v6_li);

    let punched = probe_obfs_udp(
      all_udp,
      &dst_li,
      key,
      true,
      io_timeout.min(Duration::from_millis(2500)),
      udp_port_cnt.clamp(1, 4),
    )
    .await;
    dst_li.clear();
    if !punched.is_empty() {
      return Ok(punched);
    }
  }

  let Some(tcp_sa) = server_tcp_addr else {
    return Err(Error::Timeout);
  };
  let tcp_obfs = dial_mux_tcp(tcp_sa, key, io_timeout).await?;
  let wrapped = ObfsLink::new(QioLink::Tcp(tcp_obfs.into_inner()), key, true);
  Ok(vec![PunchedPath {
    link: wrapped,
    remote: LinkAddr::from_tcp_addr(tcp_sa),
    rtt: Duration::from_millis(5),
  }])
}

/// Client-side obfuscated bootstrap for `bbb`: prepares local 4-lane profile, probes UDP paths
/// concurrently, and falls back to `dial_mux_tcp` when UDP fails or `tcp_only` is requested.
pub async fn boot_bbb_client(
  udp_port_cnt: usize,
  tcp_only: bool,
  remote_prof: &DualStackProfile,
  server_tcp_addr: Option<SocketAddr>,
  peer_hint: Option<IpAddr>,
  key: ObfsKey,
  io_timeout: Duration,
) -> Result<(
  Vec<PunchedPath<ObfsLink<QioLink, SlabPage>>>,
  DualStackProfile,
)> {
  let pool = bind_multi_lane_udp_pool(tcp_only, udp_port_cnt.max(1), peer_hint)?;
  let prep = prepare_dual_stack_punch(pool, CLIENT_NONCE, peer_hint).await;
  let local_prof = prep.local_prof.clone();
  let path_li = boot_bbb_client_with_prep(
    prep,
    udp_port_cnt,
    tcp_only,
    remote_prof,
    server_tcp_addr,
    key,
    io_timeout,
  )
  .await?;
  Ok((path_li, local_prof))
}
