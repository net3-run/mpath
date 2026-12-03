use std::time::{Duration, Instant};

use fastrand::u64 as rand_u64;
use hio::time::{sleep, timeout};
use mpath_hio::{LocalSlabPool, TcpLink};
use mpath_link::{AsyncLink, LinkAddr, LinkId};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ReplayWindow};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket, PunchProbeKind};

use super::TCP_DIRECT_CONNECT_MAX;
use crate::{
  Error, Result, deadline_after,
  race::{CLIENT_GLARE_NONCE, SERVER_GLARE_NONCE},
};

const OBFS_SIM_CTR_BASE: u64 = 1u64 << 60;
const SIM_VERIFY_TIMEOUT: Duration = Duration::from_millis(800);
const SIM_RETRY_BACKOFF_MIN_MS: u64 = 10;
const SIM_RETRY_BACKOFF_MAX_MS: u64 = 100;

struct SimProbeCtx {
  pool: LocalSlabPool,
  key: ObfsKey,
  dir_client: bool,
  nonce: u64,
  ctr: u64,
}

impl SimProbeCtx {
  async fn send_probe(&mut self, tcp: &TcpLink, remote: &LinkAddr, pkt: &PunchPacket) -> bool {
    let Some(mut page) = self.pool.take_for(64) else {
      return false;
    };
    page.prepare_len(OBFS_HDR_LEN + PUNCH_PKT_LEN);
    let Some(body) = page.as_mut_slice().get_mut(OBFS_HDR_LEN..) else {
      return false;
    };
    let Ok(l) = pkt.encode_to(body) else {
      return false;
    };
    let Ok(total) = self
      .key
      .seal_in_place(self.dir_client, self.ctr, page.as_mut_slice(), l)
    else {
      return false;
    };
    self.ctr = self.ctr.wrapping_add(1);
    page.truncate(total);
    let (res, _returned) = tcp.send_to(remote, page).await;
    res.is_ok()
  }

  async fn verify_link(&mut self, tcp: &TcpLink, remote: LinkAddr, deadline: Instant) -> bool {
    let sid = self.key.session_id();
    let ping = PunchPacket::ping(sid, self.nonce, 1);
    if !self.send_probe(tcp, &remote, &ping).await {
      return false;
    }

    let Some(rx_page) = self.pool.take_for(128) else {
      return false;
    };
    let wait = SIM_VERIFY_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()));
    let Ok((rx_res, mut rx_page)) = timeout(wait, tcp.recv_from(rx_page)).await else {
      return false;
    };
    let Ok((m, _)) = rx_res else {
      return false;
    };
    rx_page.truncate(m);
    let mut replay = ReplayWindow::new();
    let pkt_opt = self
      .key
      .open_in_place_checked(rx_page.as_mut_slice(), !self.dir_client, &mut replay)
      .ok()
      .and_then(|plain| PunchPacket::decode_verify(plain).ok())
      .filter(|pkt| pkt.session_token == sid && pkt.sender_nonce != self.nonce);
    drop(rx_page);

    let Some(pkt) = pkt_opt else {
      return false;
    };
    if pkt.kind == PunchProbeKind::Ping {
      let pong = pkt.pong(self.nonce);
      let _ = self.send_probe(tcp, &remote, &pong).await;
    }
    true
  }
}

/// Performs obfuscated TCP simultaneous open (`TcpLink::sim_open_reuse` + `Ping`/`Pong` verify)
/// after pre-exchanged candidates, returning a raw ready [`TcpLink`] and observed RTT.
pub async fn obfs_tcp_sim_open(
  local_bind: LinkAddr,
  remote_li: &[LinkAddr],
  key: ObfsKey,
  dir_client: bool,
  dur: Duration,
) -> Result<(TcpLink, LinkAddr, Duration)> {
  if remote_li.is_empty() {
    return Err(Error::Timeout);
  }
  let local_sa = local_bind.to_socket_addr().map_err(|_| Error::Protocol)?;
  let started = Instant::now();
  let deadline = deadline_after(dur);
  let nonce = if dir_client {
    CLIENT_GLARE_NONCE
  } else {
    SERVER_GLARE_NONCE
  };
  let mut ctx = SimProbeCtx {
    pool: LocalSlabPool::new(2),
    key,
    dir_client,
    nonce,
    ctr: OBFS_SIM_CTR_BASE,
  };

  for attempt in 0usize..4 {
    let now = Instant::now();
    if now >= deadline {
      break;
    }
    let target = remote_li[attempt % remote_li.len()];
    let Ok(target_sa) = target.to_socket_addr() else {
      continue;
    };
    let budget = TCP_DIRECT_CONNECT_MAX.min(deadline.saturating_duration_since(now));
    if let Ok(tcp) = TcpLink::sim_open_reuse(local_sa, target_sa, LinkId(0), budget).await
      && ctx.verify_link(&tcp, target, deadline).await
    {
      return Ok((tcp, target, started.elapsed()));
    }
    let jitter = Duration::from_millis(rand_u64(
      SIM_RETRY_BACKOFF_MIN_MS..=SIM_RETRY_BACKOFF_MAX_MS,
    ));
    let wait = jitter.min(deadline.saturating_duration_since(Instant::now()));
    if wait.is_zero() {
      break;
    }
    sleep(wait).await;
  }
  Err(Error::Timeout)
}
