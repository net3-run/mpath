use std::time::Duration;

use fastrand::Rng;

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
  /// Stateless ISP token-bucket policer rate in bytes/sec (`0` disables policer).
  /// Excess packets drop silently with zero added queue delay.
  pub policer_bps: u64,
  /// Stateless token bucket capacity in bytes.
  pub policer_burst_byte: u64,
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
    }
  }
}

/// Runtime shaper instance maintaining FIFO queue, stateless policer tokens,
/// and Gilbert-Elliott loss state for one unidirectional simulated channel.
#[derive(Clone, Debug)]
pub(crate) struct ChannelShaper {
  pub profile: LinkProfile,
  pub stat: SimLinkStat,
  queue_free_us: u64,
  policer_tokens_fp: u128,
  policer_stamp_us: u64,
  in_burst: bool,
}

impl ChannelShaper {
  pub fn new(profile: LinkProfile) -> Self {
    let init_tokens = u128::from(profile.policer_burst_byte) * 1_000_000;
    Self {
      profile,
      stat: SimLinkStat::default(),
      queue_free_us: 0,
      policer_tokens_fp: init_tokens,
      policer_stamp_us: 0,
      in_burst: false,
    }
  }

  /// Applies only the stateless UDP token-bucket policer, recording `drop_policer`.
  pub fn meter_policer(&mut self, now_us: u64, byte_len: usize, is_udp: bool) -> bool {
    if is_udp && self.profile.policer_bps > 0 {
      let dt_us = now_us.saturating_sub(self.policer_stamp_us);
      self.policer_stamp_us = now_us;
      let cap_fp = u128::from(self.profile.policer_burst_byte.max(byte_len as u64)) * 1_000_000;
      let added_fp = u128::from(self.profile.policer_bps).saturating_mul(u128::from(dt_us));
      self.policer_tokens_fp = (self.policer_tokens_fp + added_fp).min(cap_fp);
      let need_fp = u128::from(byte_len as u64) * 1_000_000;
      if self.policer_tokens_fp < need_fp {
        self.stat.drop_policer += 1;
        return false;
      }
      self.policer_tokens_fp -= need_fp;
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
  ) -> Option<u64> {
    self.schedule_transit(now_us, byte_len, is_udp, true, rng)
  }

  /// Processes one outbound packet with optional inline policer check so shared
  /// node bottlenecks and per-5-tuple policers compose cleanly.
  pub fn schedule_transit(
    &mut self,
    now_us: u64,
    byte_len: usize,
    is_udp: bool,
    apply_policer: bool,
    rng: &mut Rng,
  ) -> Option<u64> {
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

    // 1. Stateless ISP token-bucket policer (zero queueing delay).
    if apply_policer && !self.meter_policer(now_us, byte_len, is_udp) {
      return None;
    }

    // 2. DropTail bottleneck serialization queue (TCP relies on kernel pacing, but UDP observes FIFO).
    let tx_finish_us = if self.profile.bw_bps > 0 {
      let serial_us = u64::try_from(
        u128::from(byte_len as u64).saturating_mul(1_000_000) / u128::from(self.profile.bw_bps),
      )
      .unwrap_or(1)
      .max(1);
      let start_us = self.queue_free_us.max(now_us);
      let finish_us = start_us.saturating_add(serial_us);
      if self.profile.queue_byte_cap > 0 {
        let queued_us = finish_us.saturating_sub(now_us);
        let max_backlog_us = u64::try_from(
          u128::from(self.profile.queue_byte_cap as u64).saturating_mul(1_000_000)
            / u128::from(self.profile.bw_bps),
        )
        .unwrap_or(u64::MAX);
        if is_udp && queued_us > max_backlog_us {
          self.stat.drop_queue += 1;
          return None;
        }
      }
      self.queue_free_us = finish_us;
      finish_us
    } else {
      now_us
    };

    // 3. Random i.i.d. + Gilbert-Elliott burst loss (applies to UDP; reliable TCP retransmits underneath).
    if is_udp {
      if self.profile.ge_enter_ppm > 0 {
        self.in_burst = if self.in_burst {
          rng.u32(0..1_000_000) < self.profile.ge_stay_ppm
        } else {
          rng.u32(0..1_000_000) < self.profile.ge_enter_ppm
        };
        if self.in_burst {
          self.stat.drop_random += 1;
          return None;
        }
      }
      if self.profile.loss_ppm > 0 && rng.u32(0..1_000_000) < self.profile.loss_ppm {
        self.stat.drop_random += 1;
        return None;
      }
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
      if is_udp && self.profile.reorder_ppm > 0 && rng.u32(0..1_000_000) < self.profile.reorder_ppm
      {
        self.stat.reorder_pkt += 1;
        u64::try_from(self.profile.reorder_delay.as_micros()).unwrap_or(0)
      } else {
        0
      };
    let heavy_us = if is_udp
      && self.profile.heavy_tail_ppm > 0
      && rng.u32(0..1_000_000) < self.profile.heavy_tail_ppm
    {
      u64::try_from(self.profile.heavy_tail_delay.as_micros()).unwrap_or(0)
    } else {
      0
    };

    let mut deliver_us = tx_finish_us
      .saturating_add(prop_us)
      .saturating_add(jitter_us)
      .saturating_add(reorder_us)
      .saturating_add(heavy_us);

    if is_udp && byte_len <= 160 && !self.profile.ack_compress_span.is_zero() {
      let span_us = u64::try_from(self.profile.ack_compress_span.as_micros()).unwrap_or(0);
      if span_us > 1 {
        deliver_us = deliver_us.div_ceil(span_us).saturating_mul(span_us);
      }
    }

    Some(deliver_us)
  }
}
