use std::time::Duration;

use fastrand::Rng;
use mpath_link::{ECN_CE, ECN_ECT0, ECN_NOT_ECT};

/// Fixed-point scale for token-bucket accounting (tokens × 1e6).
const TOKEN_FP: u128 = 1_000_000;
/// Microseconds per second.
const US_PER_S: u128 = 1_000_000;
/// Total probability denominator in parts per million.
const PPM: u32 = 1_000_000;
/// ACK coalescing threshold: packets at or below this size are compressible.
const ACK_COMPRESS_MAX_BYTE: usize = 160;

/// Observable counters accumulated along a simulated link direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SimLinkStat {
  pub tx_pkt: u64,
  pub rx_pkt: u64,
  pub tx_byte: u64,
  pub rx_byte: u64,
  pub drop_random: u64,
  pub drop_queue: u64,
  pub drop_policer: u64,
  pub drop_nat: u64,
  pub drop_blocked: u64,
  pub drop_blackout: u64,
  pub drop_mtu: u64,
  pub drop_codel: u64,
  pub mark_ecn: u64,
  pub tcp_rto: u64,
  pub reorder_pkt: u64,
}

/// Configurable physical & ISP-policer characteristics of a simulated path.
#[derive(Clone, Copy, Debug)]
pub struct LinkProfile {
  /// One-way baseline propagation delay.
  pub prop_delay: Duration,
  /// Maximum uniform random jitter added atop `prop_delay`.
  pub jitter: Duration,
  /// Bottleneck serialization bandwidth in bytes/sec (`0` disables FIFO bottleneck).
  pub bw_bps: u64,
  /// DropTail FIFO queue ceiling in bytes (`0` disables drop cap).
  pub queue_byte_cap: usize,
  /// Stateless ISP committed token-bucket rate in bytes/sec (`0` disables policer).
  /// Excess packets drop silently with zero added queue delay.
  pub policer_bps: u64,
  /// Committed token bucket capacity in bytes.
  pub policer_burst_byte: u64,
  /// trTCM peak token-bucket rate in bytes/sec (`0` keeps the single-rate policer).
  pub policer_peak_bps: u64,
  /// trTCM peak token bucket capacity in bytes.
  pub policer_peak_burst_byte: u64,
  /// Forwards trTCM yellow packets with an ECN mark instead of dropping them.
  pub policer_ecn: bool,
  /// Random packet loss in parts per million (`0..=1_000_000`).
  pub loss_ppm: u32,
  /// Gilbert-Elliott transition into burst-loss state (`0` disables burst model).
  pub ge_enter_ppm: u32,
  /// Gilbert-Elliott probability of staying in burst-loss state.
  pub ge_stay_ppm: u32,
  /// Probability of adding `reorder_delay` to a packet (`0..=1_000_000`).
  pub reorder_ppm: u32,
  pub reorder_delay: Duration,
  /// Rare heavy-tail spike probability in ppm and extra added delay.
  pub heavy_tail_ppm: u32,
  pub heavy_tail_delay: Duration,
  /// Coalesces small ACKs (`byte_len <= 160`) into periodic delivery batches.
  pub ack_compress_span: Duration,
  /// Drops all traffic (simulated outage / path failover blackout).
  pub blackout: bool,
  /// Drops all UDP datagrams while permitting reliable TCP carriers.
  pub block_udp: bool,
  /// Path MTU blackhole: larger datagrams are silently dropped (`0` disables).
  pub mtu: u16,
  /// CoDel sojourn target (`0` disables the AQM).
  pub codel_target: Duration,
  /// CoDel drop/mark interval while the sojourn stays above target.
  pub codel_interval: Duration,
  /// Marks ECN CE on CoDel target violations instead of dropping.
  pub codel_ecn: bool,
  /// Retransmission timeout added when a reliable TCP carrier loses a segment.
  pub tcp_rto: Duration,
}

impl Default for LinkProfile {
  fn default() -> Self {
    Self {
      prop_delay: Duration::from_millis(20),
      jitter: Duration::ZERO,
      bw_bps: 0,
      queue_byte_cap: 0,
      policer_bps: 0,
      policer_burst_byte: 0,
      policer_peak_bps: 0,
      policer_peak_burst_byte: 0,
      policer_ecn: false,
      loss_ppm: 0,
      ge_enter_ppm: 0,
      ge_stay_ppm: 0,
      reorder_ppm: 0,
      reorder_delay: Duration::ZERO,
      heavy_tail_ppm: 0,
      heavy_tail_delay: Duration::ZERO,
      ack_compress_span: Duration::ZERO,
      blackout: false,
      block_udp: false,
      mtu: 0,
      codel_target: Duration::ZERO,
      codel_interval: Duration::from_millis(100),
      codel_ecn: false,
      tcp_rto: Duration::from_millis(200),
    }
  }
}

/// Runtime shaper instance maintaining FIFO queue, token buckets, CoDel state,
/// and Gilbert-Elliott loss state for one unidirectional simulated channel.
#[derive(Clone, Debug)]
pub(crate) struct ChannelShaper {
  pub profile: LinkProfile,
  pub stat: SimLinkStat,
  queue_free_us: u64,
  policer_tokens_fp: u128,
  policer_stamp_us: u64,
  peak_tokens_fp: u128,
  peak_stamp_us: u64,
  in_burst: bool,
  /// Absolute microsecond deadline before which CoDel stays out of dropping mode.
  codel_first_above_us: Option<u64>,
  /// Next scheduled CoDel drop/mark time while in dropping mode.
  codel_drop_next_us: Option<u64>,
  /// Drops observed while in dropping mode; scales the drop interval.
  codel_count: u32,
  tcp_hold_us: u64,
  tcp_floor_us: u64,
}

impl ChannelShaper {
  pub fn new(profile: LinkProfile) -> Self {
    Self {
      profile,
      stat: SimLinkStat::default(),
      queue_free_us: 0,
      policer_tokens_fp: u128::from(profile.policer_burst_byte) * TOKEN_FP,
      policer_stamp_us: 0,
      peak_tokens_fp: u128::from(profile.policer_peak_burst_byte) * TOKEN_FP,
      peak_stamp_us: 0,
      in_burst: false,
      codel_first_above_us: None,
      codel_drop_next_us: None,
      codel_count: 0,
      tcp_hold_us: 0,
      tcp_floor_us: 0,
    }
  }

  /// Applies the trTCM/single-rate policer to one UDP packet, recording drops
  /// and ECN marks in `ecn`. Reliable TCP carriers bypass stateless policing.
  pub fn meter_policer(
    &mut self,
    now_us: u64,
    byte_len: usize,
    is_udp: bool,
    ecn: &mut u8,
  ) -> bool {
    if !is_udp {
      return true;
    }
    let need_fp = u128::from(byte_len as u64) * TOKEN_FP;

    if self.profile.policer_peak_bps > 0 {
      let cap_fp = u128::from(self.profile.policer_peak_burst_byte.max(byte_len as u64)) * TOKEN_FP;
      let dt_us = now_us.saturating_sub(self.peak_stamp_us);
      self.peak_stamp_us = now_us;
      let added_fp = u128::from(self.profile.policer_peak_bps).saturating_mul(u128::from(dt_us));
      self.peak_tokens_fp = (self.peak_tokens_fp + added_fp).min(cap_fp);
      if self.peak_tokens_fp < need_fp {
        self.stat.drop_policer += 1;
        return false;
      }
      self.peak_tokens_fp -= need_fp;
    }

    if self.profile.policer_bps > 0 {
      let cap_fp = u128::from(self.profile.policer_burst_byte.max(byte_len as u64)) * TOKEN_FP;
      let dt_us = now_us.saturating_sub(self.policer_stamp_us);
      self.policer_stamp_us = now_us;
      let added_fp = u128::from(self.profile.policer_bps).saturating_mul(u128::from(dt_us));
      self.policer_tokens_fp = (self.policer_tokens_fp + added_fp).min(cap_fp);
      if self.policer_tokens_fp < need_fp {
        if self.profile.policer_ecn {
          if *ecn != ECN_CE {
            *ecn = ECN_CE;
            self.stat.mark_ecn += 1;
          }
        } else {
          self.stat.drop_policer += 1;
          return false;
        }
      } else {
        self.policer_tokens_fp -= need_fp;
      }
    }
    true
  }

  /// Processes one outbound packet at `now_us`, returning `Some(deliver_us)` or `None` if dropped.
  pub fn schedule_packet(
    &mut self,
    now_us: u64,
    byte_len: usize,
    is_udp: bool,
    rng: &mut Rng,
  ) -> Option<(u64, u8)> {
    let ecn = if is_udp { ECN_ECT0 } else { ECN_NOT_ECT };
    self.schedule_transit(now_us, byte_len, is_udp, true, ecn, rng)
  }

  /// Processes one outbound packet with optional inline policer check so shared
  /// node bottlenecks and per-5-tuple policers compose cleanly.
  pub fn schedule_transit(
    &mut self,
    now_us: u64,
    byte_len: usize,
    is_udp: bool,
    apply_policer: bool,
    mut ecn: u8,
    rng: &mut Rng,
  ) -> Option<(u64, u8)> {
    self.stat.tx_pkt += 1;
    self.stat.tx_byte = self.stat.tx_byte.saturating_add(byte_len as u64);

    if self.profile.blackout {
      self.stat.drop_blackout += 1;
      return None;
    }

    if is_udp && self.profile.block_udp {
      self.stat.drop_blocked += 1;
      return None;
    }

    // 0. Path MTU blackhole: oversize datagrams vanish without ICMP feedback.
    if self.profile.mtu > 0 && byte_len > usize::from(self.profile.mtu) {
      self.stat.drop_mtu += 1;
      return None;
    }

    // 1. Stateless ISP token-bucket policer (zero queueing delay).
    if apply_policer && !self.meter_policer(now_us, byte_len, is_udp, &mut ecn) {
      return None;
    }

    // 2. DropTail bottleneck serialization queue (TCP relies on kernel pacing, but UDP observes FIFO).
    let rto_us = u64::try_from(self.profile.tcp_rto.as_micros()).unwrap_or(0);
    let mut tcp_late_us = 0u64;
    let tx_finish_us = if self.profile.bw_bps > 0 {
      let serial_us = u64::try_from(
        u128::from(byte_len as u64).saturating_mul(US_PER_S) / u128::from(self.profile.bw_bps),
      )
      .unwrap_or(1)
      .max(1);
      let start_us = self.queue_free_us.max(now_us);
      let finish_us = start_us.saturating_add(serial_us);
      if self.profile.queue_byte_cap > 0 {
        let queued_us = finish_us.saturating_sub(now_us);
        let max_backlog_us = u64::try_from(
          u128::from(self.profile.queue_byte_cap as u64).saturating_mul(US_PER_S)
            / u128::from(self.profile.bw_bps),
        )
        .unwrap_or(u64::MAX);
        if queued_us > max_backlog_us {
          if is_udp {
            self.stat.drop_queue += 1;
            return None;
          }
          // A reliable carrier retransmits the dropped segment after one RTO.
          self.stat.tcp_rto += 1;
          tcp_late_us = rto_us;
        }
      }
      self.queue_free_us = finish_us;
      finish_us
    } else {
      now_us
    };

    // 3. Random i.i.d. + Gilbert-Elliott burst loss. TCP carriers convert each
    // loss into an RTO hold so the byte stream stays ordered and lossless.
    if self.profile.ge_enter_ppm > 0 {
      self.in_burst = if self.in_burst {
        rng.u32(0..PPM) < self.profile.ge_stay_ppm
      } else {
        rng.u32(0..PPM) < self.profile.ge_enter_ppm
      };
      if self.in_burst {
        if is_udp {
          self.stat.drop_random += 1;
          return None;
        }
        self.stat.tcp_rto += 1;
        tcp_late_us = tcp_late_us.saturating_add(rto_us);
      }
    }
    if self.profile.loss_ppm > 0 && rng.u32(0..PPM) < self.profile.loss_ppm {
      if is_udp {
        self.stat.drop_random += 1;
        return None;
      }
      self.stat.tcp_rto += 1;
      tcp_late_us = tcp_late_us.saturating_add(rto_us);
    }

    // 4. Propagation delay + jitter + packet reordering + heavy-tail spikes + ACK compression.
    let prop_us = u64::try_from(self.profile.prop_delay.as_micros()).unwrap_or(0);
    let jitter_max = u64::try_from(self.profile.jitter.as_micros()).unwrap_or(0);
    let jitter_us = if jitter_max > 0 {
      rng.u64(0..=jitter_max)
    } else {
      0
    };
    let reorder_us =
      if is_udp && self.profile.reorder_ppm > 0 && rng.u32(0..PPM) < self.profile.reorder_ppm {
        self.stat.reorder_pkt += 1;
        u64::try_from(self.profile.reorder_delay.as_micros()).unwrap_or(0)
      } else {
        0
      };
    let heavy_us =
      if is_udp && self.profile.heavy_tail_ppm > 0 && rng.u32(0..PPM) < self.profile.heavy_tail_ppm
      {
        u64::try_from(self.profile.heavy_tail_delay.as_micros()).unwrap_or(0)
      } else {
        0
      };

    // 5. CoDel AQM on UDP: wait out `first_above_time`, then mark ECN or drop
    // at `interval / sqrt(count)` cadence while the sojourn stays above target.
    if is_udp && !self.profile.codel_target.is_zero() && self.profile.bw_bps > 0 {
      let target_us = u64::try_from(self.profile.codel_target.as_micros()).unwrap_or(u64::MAX);
      let interval_us = u64::try_from(self.profile.codel_interval.as_micros())
        .unwrap_or(0)
        .max(1);
      let above = tx_finish_us.saturating_sub(now_us) > target_us;
      if !above {
        self.codel_first_above_us = None;
        self.codel_drop_next_us = None;
        self.codel_count = 0;
      } else {
        match self.codel_first_above_us {
          None => self.codel_first_above_us = Some(now_us.saturating_add(interval_us)),
          Some(first) if now_us >= first => {
            if now_us >= self.codel_drop_next_us.unwrap_or(now_us) {
              if self.profile.codel_ecn {
                if ecn != ECN_CE {
                  ecn = ECN_CE;
                  self.stat.mark_ecn += 1;
                }
              } else {
                self.stat.drop_codel += 1;
                return None;
              }
              self.codel_count = self.codel_count.saturating_add(1);
              let step_us = interval_us / u64::from(self.codel_count).isqrt().max(1);
              self.codel_drop_next_us = Some(now_us.saturating_add(step_us));
            }
          }
          Some(_) => {}
        }
      }
    }

    let mut deliver_us = tx_finish_us
      .saturating_add(prop_us)
      .saturating_add(jitter_us)
      .saturating_add(reorder_us)
      .saturating_add(heavy_us)
      .saturating_add(tcp_late_us);

    if is_udp {
      if byte_len <= ACK_COMPRESS_MAX_BYTE && !self.profile.ack_compress_span.is_zero() {
        let span_us = u64::try_from(self.profile.ack_compress_span.as_micros()).unwrap_or(0);
        if span_us > 1 {
          deliver_us = deliver_us.div_ceil(span_us).saturating_mul(span_us);
        }
      }
    } else {
      // Reliable carriers deliver in order: fold jitter into a monotonic floor
      // and hold every segment until the current RTO recovery point.
      self.tcp_hold_us = self.tcp_hold_us.max(now_us.saturating_add(tcp_late_us));
      deliver_us = deliver_us.max(self.tcp_hold_us).max(self.tcp_floor_us);
      self.tcp_floor_us = deliver_us;
    }

    Some((deliver_us, ecn))
  }
}
