//! Rate-limited snapshot writer used by the client session loop.

use std::{path::PathBuf, process, time::Instant};

use mpath_core::PathStat;
use mpath_hio::{HioLink, HioMpConn, SlabPage};
use mpath_obfs::ObfsLink;

use super::{
  ClientKind, ClientPhase, ClientStat, PUBLISH_INTERVAL, PathRow, StatBody, publish, unix_now,
};

/// Static description of one client process used to build snapshots.
#[derive(Clone, Debug)]
pub struct PubCtx {
  pub sock_path: PathBuf,
  pub uuid: [u8; 16],
  pub peer: String,
  pub kind: ClientKind,
  pub tcp_only: bool,
}

/// Snapshot writer for one session loop.
///
/// The loop already wakes up every few hundred milliseconds for heartbeats, so a
/// snapshot costs one small `write` per [`PUBLISH_INTERVAL`] and never touches
/// the transport. Snapshots are also written immediately when the phase changes,
/// which is exactly when an operator is watching.
pub struct ClientPub {
  ctx: PubCtx,
  start_unix: u64,
  next_at: Instant,
  last_phase: ClientPhase,
  path_buf: Vec<PathStat>,
}

impl ClientPub {
  /// Creates a publisher whose first snapshot is written on the next tick.
  #[must_use]
  pub fn new(ctx: PubCtx) -> Self {
    Self {
      ctx,
      start_unix: unix_now(),
      next_at: Instant::now(),
      last_phase: ClientPhase::Connecting,
      path_buf: Vec::new(),
    }
  }

  /// Publishes a snapshot when the interval elapsed or the session phase changed.
  pub fn tick(
    &mut self,
    conn: &HioMpConn<ObfsLink<HioLink, SlabPage>>,
    phase: ClientPhase,
    roam_attempt_cnt: u16,
    roam_retry_sec: u32,
  ) {
    let now = Instant::now();
    if phase == self.last_phase && now < self.next_at {
      return;
    }
    self.last_phase = phase;
    self.next_at = now + PUBLISH_INTERVAL;

    conn.path_stat_into(&mut self.path_buf);
    let local_li = conn.local_addr_li();
    let mut path_li = Vec::with_capacity(self.path_buf.len());
    let mut tx_byte = 0u64;
    let mut rx_byte = 0u64;
    for path in &self.path_buf {
      tx_byte = tx_byte.saturating_add(path.delivered);
      rx_byte = rx_byte.saturating_add(path.rx_byte);
      path_li.push(PathRow {
        slot: path.slot,
        state: path.state.code(),
        reliable: path.reliable,
        ipv6: path.ipv6,
        srtt_us: path.srtt_us,
        loss_ppm: path.loss_ppm,
        cwnd: path.cwnd,
        inflight: path.inflight,
        tx_byte: path.delivered,
        rx_byte: path.rx_byte,
        mtu: path.mtu,
        local: local_li.get(usize::from(path.link_idx)).copied(),
        remote: path.remote,
      });
    }
    let stat = conn.stats();
    let silence = now.saturating_duration_since(conn.last_recv_at());
    let snap = ClientStat {
      pid: process::id(),
      start_unix: self.start_unix,
      uuid: self.ctx.uuid,
      peer: self.ctx.peer.clone(),
      mode: self.ctx.kind.code(),
      phase: phase.code(),
      tcp_only: self.ctx.tcp_only,
      age_sec: unix_now().saturating_sub(self.start_unix),
      silence_ms: u32::try_from(silence.as_millis()).unwrap_or(u32::MAX),
      srtt_us: u32::try_from(stat.srtt.as_micros()).unwrap_or(u32::MAX),
      loss_ppm: stat.loss_ppm,
      tx_byte,
      rx_byte,
      roam_attempt_cnt,
      roam_retry_sec,
      path_li,
    };
    publish(&self.ctx.sock_path, StatBody::Client(snap));
  }
}

impl Drop for ClientPub {
  fn drop(&mut self) {
    super::remove(&self.ctx.sock_path, process::id());
  }
}
