use std::time::Duration;

use mpath_cc::CongestionConfig;

/// Standard IPv4 initial datagram payload budget per path before DPLPMTUD probes upward.
pub const MTU_BASE: u16 = 1340;
/// Smallest usable datagram; below this the path is unusable.
pub const MTU_MIN: u16 = 1200;
/// IPv4 Ethernet UDP payload ceiling (`1500 - 20 IP - 8 UDP`).
pub const MTU_MAX_V4: u16 = 1472;
/// IPv6 Ethernet UDP payload ceiling (`1500 - 40 IPv6 - 8 UDP`).
pub const MTU_MAX_V6: u16 = 1452;
/// Default MTU probe ceiling (IPv4 standard Ethernet).
pub const MTU_MAX: u16 = MTU_MAX_V4;
/// Upper jumbo-frame MTU ceiling accepted when explicitly configured.
pub const MTU_HARD_MAX: u16 = 8972;
/// Hard session-wide send window ceiling.
pub const WND_MAX: u64 = 64 * 1024 * 1024;

const WND_INIT: u64 = 4 * 1024 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const KEEPALIVE: Duration = Duration::from_secs(15);
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const CONTROL_BPS: u64 = 4 * 1024 * 1024;
const CONTROL_BURST_PKT: u32 = 32;
const SMOOTH_FLOOR: Duration = Duration::from_millis(25);
const PATH_MAX: usize = 32;
const ACK_DELAY: Duration = Duration::from_millis(4);
const ACK_EVERY_PKT: u16 = 16;

/// Session tuning shared by the sans-I/O core and both driver layers.
///
/// Every field has a working default; callers usually tweak at most `cc`,
/// `max_wnd` and the MTU bounds.
#[derive(Clone, Debug)]
pub struct MpConfig {
  /// Datagram budget used until MTU probing confirms more.
  pub mtu_base: u16,
  /// MTU probe ceiling; `<= mtu_base` disables probing.
  pub mtu_max: u16,
  /// Session-wide send window cap in bytes, clamped to [`WND_MAX`].
  pub max_wnd: u64,
  /// Per-stream application send-queue cap in bytes, clamped to [`WND_MAX`].
  ///
  /// This bounds memory held before segmentation; the network window remains
  /// governed by [`Self::max_wnd`]. `0` means use `max_wnd`.
  pub tx_buf_max: u64,
  /// Receive window advertised to the peer in bytes, clamped to [`WND_MAX`].
  pub recv_wnd_max: u64,
  /// Receive window carried in the handshake before any measurement.
  pub init_wnd: u64,
  /// Time budget for `Hello` -> `HelloAck`.
  pub handshake_timeout: Duration,
  /// Idle interval after which a `Ping` is emitted.
  pub keepalive: Duration,
  /// Silence period after which the session tears down.
  pub idle_timeout: Duration,
  /// Refill rate of the per-path control-frame byte budget.
  pub control_bps: u64,
  /// Burst allowance of the control budget in packets.
  pub control_burst_pkt: u32,
  /// Guaranteed minimum spacing-based share for the `Smooth` lane: when the
  /// lane has data but was starved longer than this, it preempts one slot.
  pub smooth_floor: Duration,
  /// Upper bound on tracked paths per session.
  pub path_max: usize,
  /// Deferred-ack ceiling; `ACK_DELAY`-bounded batching.
  pub ack_delay: Duration,
  /// Steady-state ACK decimation interval in ack-eliciting packets received.
  pub ack_every_pkt: u16,
  /// Systematic FEC data block length (`1..=16`, default `8`).
  pub fec_group_len: u8,
  /// Parity packets emitted per FEC block (`0..=2`, default `0` = disabled).
  pub fec_parity_cnt: u8,
  /// Congestion controllers inherit `max_cwnd = min(cc.max_cwnd, max_wnd)`.
  pub cc: CongestionConfig,
}

impl Default for MpConfig {
  fn default() -> Self {
    let mut cc = CongestionConfig::default();
    cc.max_cwnd = cc.max_cwnd.min(WND_MAX);
    Self {
      mtu_base: MTU_BASE,
      mtu_max: MTU_MAX,
      max_wnd: WND_MAX,
      tx_buf_max: WND_MAX,
      recv_wnd_max: WND_MAX,
      init_wnd: WND_INIT,
      handshake_timeout: HANDSHAKE_TIMEOUT,
      keepalive: KEEPALIVE,
      idle_timeout: IDLE_TIMEOUT,
      control_bps: CONTROL_BPS,
      control_burst_pkt: CONTROL_BURST_PKT,
      smooth_floor: SMOOTH_FLOOR,
      path_max: PATH_MAX,
      ack_delay: ACK_DELAY,
      ack_every_pkt: ACK_EVERY_PKT,
      fec_group_len: 8,
      fec_parity_cnt: 0,
      cc,
    }
  }
}

impl MpConfig {
  /// Effective datagram payload budget clamped into [`MTU_MIN`]..=[`MTU_HARD_MAX`].
  #[must_use]
  pub const fn mtu_clamped(&self, mtu: u16) -> u16 {
    if mtu < MTU_MIN {
      MTU_MIN
    } else if mtu > MTU_HARD_MAX {
      MTU_HARD_MAX
    } else {
      mtu
    }
  }

  /// Probe ceiling for a path's address family (`1472` IPv4 / `1452` IPv6 by default),
  /// preserving explicit lower overrides and explicit jumbo ceilings above `1472`.
  #[must_use]
  pub const fn mtu_ceiling(&self, is_ipv6: bool) -> u16 {
    let max = self.mtu_clamped(self.mtu_max);
    if is_ipv6 && max <= MTU_MAX_V4 && max > MTU_MAX_V6 {
      MTU_MAX_V6
    } else {
      max
    }
  }

  /// Session window cap actually used, always within [`WND_MAX`].
  #[must_use]
  pub const fn max_wnd_clamped(&self) -> u64 {
    if self.max_wnd == 0 || self.max_wnd > WND_MAX {
      WND_MAX
    } else {
      self.max_wnd
    }
  }

  /// Per-stream queued-byte cap actually used, always within [`WND_MAX`].
  #[must_use]
  pub const fn tx_buf_max_clamped(&self) -> u64 {
    if self.tx_buf_max == 0 {
      self.max_wnd_clamped()
    } else if self.tx_buf_max > WND_MAX {
      WND_MAX
    } else {
      self.tx_buf_max
    }
  }

  /// Receive window advertised to the peer, always within [`WND_MAX`].
  #[must_use]
  pub const fn recv_wnd_clamped(&self) -> u64 {
    if self.recv_wnd_max == 0 || self.recv_wnd_max > WND_MAX {
      WND_MAX
    } else {
      self.recv_wnd_max
    }
  }

  /// Initial receive window carried in the handshake.
  #[must_use]
  pub const fn init_wnd_clamped(&self) -> u64 {
    if self.init_wnd == 0 || self.init_wnd > WND_MAX {
      WND_MAX
    } else {
      self.init_wnd
    }
  }
}
