//! Dual-stack public IPv4 & IPv6 discovery, STUN classification, BitTorrent IPv6
//! Mainline DHT (BEP 32 / BEP 42) + China mirror cold-start, and cross-platform
//! OS network change monitoring over `hio`.

use std::time::{Duration, Instant};

use hio::{
  Either, select,
  sync::{AbortSource, AbortToken},
};
mod addr;
mod builtin;
#[cfg(any(feature = "dht", feature = "mirror"))]
mod dht;
mod error;
mod global;
mod netmon;
mod racer;
mod service;
mod stun;

pub use addr::{
  IpFamily, LocalNetInfo, is_cn_ipv6, is_overlay_iface, is_overlay_ipv4, is_overlay_ipv6,
  is_virtual_iface, scan_local_iface_li,
};
pub use builtin::{
  BUILTIN_CN_MIRROR_TORRENT_INDEX_LI, BUILTIN_DHT_SEED_LI, BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI,
  BuiltinDhtSpec, BuiltinStunSpec, DHT_BOOTSTRAP_HOST_LI, EASYTIER_TXT_V4, EASYTIER_TXT_V6,
};
#[cfg(feature = "dht")]
pub use dht::bencode::{
  BVal, DhtFindNodeResp, TorrentMeta, decode_bencode, decode_compact_socket_addr,
  decode_find_node_resp, decode_tracker_peer_li, encode_bt_handshake, encode_find_node,
  parse_bt_port_from_stream, parse_torrent_meta, sha1_digest,
};
#[cfg(all(feature = "dht", feature = "doh"))]
pub use dht::client::DhtProber;
#[cfg(feature = "mirror")]
pub use dht::mirror::cold_start_v6_dht_node_li;
pub use error::{Error, Result};
pub use global::{
  ReplicaRx, ReplicaTx, clear_default, current, ensure_started, install_default, refresh_now,
  replica_channel, spawn_replica_listener, wait_ready,
};
pub use netmon::{
  MockNetChangeSource, NetChangeEvent, NetChangeKind, NetChangeSource, PlatformNetMonitor,
  PollNetMonitor,
};
pub use racer::{
  ConsensusTally, HedgedCfg, ProbeVote, QuorumStatus, SourceHealth, order_health_li,
  race_for_quorum,
};
pub use service::{PubIpCfg, PubIpService, PubIpSnapshot};
pub use stun::{
  NatProbeResult, StunSample, classify_nat, probe_stun_batch, probe_stun_ephemeral,
  probe_stun_once, reflect_tcp_socket, reflect_udp_socket,
};

/// RAII guard that triggers an [`AbortSource`] when dropped so cancelled parent
/// futures never leave detached child tasks running.
pub(crate) struct AbortOnDrop(AbortSource);

impl AbortOnDrop {
  pub(crate) fn new() -> Self {
    Self(AbortSource::new())
  }

  pub(crate) fn token(&self) -> AbortToken {
    self.0.token()
  }

  pub(crate) fn abort(&self) {
    self.0.abort();
  }
}

impl Drop for AbortOnDrop {
  fn drop(&mut self) {
    self.0.abort();
  }
}

/// Races `fut` against an [`AbortToken`], returning `None` when cancelled.
pub(crate) async fn race_abort<F: Future>(stop: &AbortToken, fut: F) -> Option<F::Output> {
  if stop.is_aborted() {
    return None;
  }
  match select(stop.aborted(), fut).await {
    Either::Left(()) => None,
    Either::Right(out) => Some(out),
  }
}

/// Computes a saturating monotonic deadline that never panics on `Duration::MAX`.
pub(crate) fn deadline_after(dur: Duration) -> Instant {
  let now = Instant::now();
  now
    .checked_add(dur)
    .or_else(|| now.checked_add(Duration::from_secs(86_400 * 365 * 10)))
    .unwrap_or(now)
}
