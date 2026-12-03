//! Systematic encoder with an adaptive parity density ladder.

use bytes::Bytes;

use super::{
  frame::{FEC_MAX_DATA, FEC_MAX_PARITY, FecParityFrame, SYM_LEN_HDR, write_sym_hdr},
  gf::{GF_EXP, gf_mul_xor_slice},
};

/// Acked data packets per loss-estimation window.
const FEC_SAMPLE_ACK_PKT: u32 = 128;
/// Quiet acked packets before the density rung decays one step.
const FEC_DECAY_ACK_PKT: u32 = 1024;
/// Recovery demand is scaled up by `3/2` to cover bursty loss, where a single
/// declared hole often hides a multi-packet burst.
const FEC_DEMAND_NUM: u32 = 3;
const FEC_DEMAND_DEN: u32 = 2;
/// Hard cap on adaptive parity overhead. Up to 10% loss must stay within 25%;
/// beyond that parity stays bounded and the residual falls back to repair.
const FEC_MAX_OVERHEAD_PPM: u32 = 250_000;
/// Density ladder ordered by strictly increasing parity overhead `R / K`.
/// A target overhead picks the first rung at or above it, so density tracks
/// observed demand in 1/14 steps instead of jumping to a single dense step.
const FEC_LADDER: [(u8, u8); 13] = [
  (16, 1),
  (14, 1),
  (12, 1),
  (10, 1),
  (8, 1),
  (14, 2),
  (12, 2),
  (10, 2),
  (8, 2),
  (7, 2),
  (6, 2),
  (5, 2),
  (4, 2),
];

/// Parity overhead of a `(K, R)` pair in parts per million.
#[must_use]
#[inline]
const fn overhead_ppm(k: u8, r: u8) -> u32 {
  if k == 0 {
    return u32::MAX;
  }
  (r as u32 * 1_000_000) / k as u32
}

/// Per-path systematic RS(K, R <= 2) encoder accumulating fixed-size parity blocks.
#[derive(Clone, Debug)]
pub struct FecEncoder {
  group_len: u8,
  parity_cnt: u8,
  base_group_len: u8,
  base_parity_cnt: u8,
  /// Adaptive rungs above the configured `(K, R)`; `0` is the configured pair.
  rung: u8,
  last_recovered: u64,
  win_acked: u32,
  win_recovered: u32,
  win_lost: u32,
  quiet_acked: u32,
  next_group_id: u32,
  count: usize,
  max_sym_len: usize,
  seq_li: [u32; FEC_MAX_DATA],
  p0: Vec<u8>,
  p1: Vec<u8>,
  scratch: Vec<u8>,
}

impl FecEncoder {
  /// Create an encoder with block length `group_len` (`1..=16`) and `parity_cnt` (`0..=2`).
  #[must_use]
  pub fn new(group_len: u8, parity_cnt: u8) -> Self {
    let k = group_len.clamp(1, FEC_MAX_DATA as u8);
    let r = parity_cnt.min(FEC_MAX_PARITY as u8);
    Self {
      group_len: k,
      parity_cnt: r,
      base_group_len: k,
      base_parity_cnt: r,
      rung: 0,
      last_recovered: 0,
      win_acked: 0,
      win_recovered: 0,
      win_lost: 0,
      quiet_acked: 0,
      next_group_id: 0,
      count: 0,
      max_sym_len: 0,
      seq_li: [0; FEC_MAX_DATA],
      p0: Vec::new(),
      p1: Vec::new(),
      scratch: Vec::new(),
    }
  }

  /// Current data symbols per FEC block (adaptive).
  #[must_use]
  #[inline]
  pub const fn group_len(&self) -> u8 {
    self.group_len
  }

  /// Current parity symbols per FEC block (adaptive).
  #[must_use]
  #[inline]
  pub const fn parity_cnt(&self) -> u8 {
    self.parity_cnt
  }

  /// Configured parity symbols per block before adaptation.
  #[must_use]
  #[inline]
  pub const fn base_parity_cnt(&self) -> u8 {
    self.base_parity_cnt
  }

  /// Current adaptive rung (`0` = configured ratio, higher = denser).
  #[must_use]
  #[inline]
  pub const fn adapt_level(&self) -> u8 {
    self.rung
  }

  /// Feeds the peer's cumulative FEC-recovered packet counter into the parity
  /// ladder. Recovered holes and locally declared losses are accumulated over
  /// an acked-packet window, so the density target follows the measured loss
  /// rate instead of jumping to the densest step on the first recovery.
  pub fn on_ack_feedback(&mut self, recovered_cnt: u64, acked_pkt: u32) {
    if self.base_parity_cnt == 0 {
      return;
    }
    let delta = if recovered_cnt >= self.last_recovered {
      recovered_cnt - self.last_recovered
    } else {
      // Peer counter restarted; re-baseline without fabricating demand.
      self.last_recovered = recovered_cnt;
      return;
    };
    self.last_recovered = recovered_cnt;
    self.win_acked = self.win_acked.saturating_add(acked_pkt);
    self.win_recovered = self
      .win_recovered
      .saturating_add(u32::try_from(delta).unwrap_or(u32::MAX));
    self.sample_loss();
  }

  /// Records one data packet declared lost locally. Retransmitted holes that
  /// parity could not repair are part of the true loss rate, so counting them
  /// keeps the target from collapsing when bursts exceed the parity depth.
  pub fn on_loss_signal(&mut self) {
    if self.base_parity_cnt == 0 {
      return;
    }
    self.win_lost = self.win_lost.saturating_add(1);
  }

  /// Configured parity overhead in ppm; zero when FEC is disabled.
  fn base_ppm(&self) -> u32 {
    overhead_ppm(self.base_group_len, self.base_parity_cnt)
  }

  /// `(K, R)` for rung `n`: `0` is the configured pair, `n > 0` walks the
  /// density ladder in increasing overhead above the configured pair.
  fn rung_param(&self, rung: u8) -> (u8, u8) {
    if rung == 0 {
      return (self.base_group_len, self.base_parity_cnt);
    }
    let base_ppm = self.base_ppm();
    let mut n = 0u8;
    for &(k, r) in &FEC_LADDER {
      if overhead_ppm(k, r) > base_ppm {
        n += 1;
        if n == rung {
          return (k, r);
        }
      }
    }
    FEC_LADDER[FEC_LADDER.len() - 1]
  }

  /// Smallest rung whose overhead covers `ppm`, or the densest rung.
  fn rung_for_ppm(&self, ppm: u32) -> u8 {
    let base_ppm = self.base_ppm();
    if ppm <= base_ppm {
      return 0;
    }
    let mut best = 0u8;
    let mut n = 0u8;
    for &(k, r) in &FEC_LADDER {
      let step_ppm = overhead_ppm(k, r);
      if step_ppm <= base_ppm {
        continue;
      }
      n += 1;
      best = n;
      if step_ppm >= ppm {
        break;
      }
    }
    best
  }

  fn reset_window(&mut self) {
    self.win_acked = 0;
    self.win_recovered = 0;
    self.win_lost = 0;
  }

  /// Re-evaluates the loss estimate once a full acked-packet window closed.
  fn sample_loss(&mut self) {
    if self.win_acked < FEC_SAMPLE_ACK_PKT {
      return;
    }
    let hole = self.win_recovered.saturating_add(self.win_lost);
    let total = self.win_acked.saturating_add(hole);
    let loss_ppm = if total == 0 {
      0
    } else {
      u32::try_from(u64::from(hole) * 1_000_000 / u64::from(total)).unwrap_or(u32::MAX)
    };
    let needed = loss_ppm.saturating_mul(FEC_DEMAND_NUM) / FEC_DEMAND_DEN;
    let needed = needed.min(FEC_MAX_OVERHEAD_PPM);
    let want = self.rung_for_ppm(needed);
    if want > self.rung {
      // One rung per sample: a single bursty window must not slam the ladder
      // to its densest step, which would then take seconds of quiet to decay.
      self.rung += 1;
      self.quiet_acked = 0;
    } else if self.rung > 0 {
      self.quiet_acked = self.quiet_acked.saturating_add(self.win_acked);
      if self.quiet_acked >= FEC_DECAY_ACK_PKT {
        self.rung -= 1;
        self.quiet_acked = 0;
      }
    }
    self.reset_window();
  }

  /// `(K, R)` target for the current density rung.
  fn desired(&self) -> (u8, u8) {
    self.rung_param(self.rung)
  }

  /// Applies the ladder at a block boundary so no pending symbol is dropped.
  /// A no-op while a block is open; the sender calls this before coding each
  /// new block.
  pub fn apply_ratio(&mut self) {
    if self.count != 0 {
      return;
    }
    let (k, r) = self.desired();
    if k != self.group_len || r != self.parity_cnt {
      self.group_len = k;
      self.parity_cnt = r;
      self.reset_block();
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_enabled(&self) -> bool {
    self.parity_cnt > 0
  }

  #[must_use]
  #[inline]
  pub const fn pending_cnt(&self) -> usize {
    self.count
  }

  /// Discard uncommitted partial block symbols.
  pub fn reset_block(&mut self) {
    self.count = 0;
    self.max_sym_len = 0;
  }

  /// Push one sent Data packet (`seq`, post-header wire `frame_bytes`).
  ///
  /// Returns `true` when the block reached `group_len` and is ready to flush.
  pub fn push_data(&mut self, seq: u32, frame_bytes: &[u8]) -> bool {
    if self.parity_cnt == 0 {
      return false;
    }
    if self.count >= usize::from(self.group_len) {
      return true;
    }
    let sym_len = SYM_LEN_HDR + frame_bytes.len();
    if sym_len > u16::MAX as usize {
      return false;
    }
    if self.count == 0 {
      self.p0.fill(0);
      if self.parity_cnt > 1 {
        self.p1.fill(0);
      }
      self.max_sym_len = 0;
    }
    if sym_len > self.p0.len() {
      self.p0.resize(sym_len, 0);
    }
    // `P1` may be allocated later than `P0` when the ladder raises parity, so
    // each accumulator tracks its own length.
    if self.parity_cnt > 1 && sym_len > self.p1.len() {
      self.p1.resize(sym_len, 0);
    }
    if self.scratch.len() < sym_len {
      self.scratch.resize(sym_len, 0);
    }
    self.max_sym_len = self.max_sym_len.max(sym_len);

    write_sym_hdr(&mut self.scratch[..sym_len], frame_bytes.len());
    self.scratch[SYM_LEN_HDR..sym_len].copy_from_slice(frame_bytes);

    let idx = self.count;
    self.seq_li[idx] = seq;
    gf_mul_xor_slice(1, &self.scratch[..sym_len], &mut self.p0[..sym_len]);
    if self.parity_cnt > 1 {
      let coeff = GF_EXP[idx];
      gf_mul_xor_slice(coeff, &self.scratch[..sym_len], &mut self.p1[..sym_len]);
    }
    self.count += 1;
    self.count >= usize::from(self.group_len)
  }

  /// Finalize the current block (full or partial flush) into `out`.
  pub fn flush(&mut self, out: &mut [Option<FecParityFrame>; FEC_MAX_PARITY]) -> usize {
    for slot in out.iter_mut() {
      *slot = None;
    }
    if self.parity_cnt == 0 || self.count == 0 {
      self.reset_block();
      return 0;
    }
    let group_id = self.next_group_id;
    self.next_group_id = self.next_group_id.wrapping_add(1);
    let data_cnt = self.count as u8;
    let sym_len = self.max_sym_len;
    let emitted = usize::from(self.parity_cnt);

    out[0] = Some(FecParityFrame {
      group_id,
      parity_idx: 0,
      data_cnt,
      seq_li: self.seq_li,
      coded: Bytes::copy_from_slice(&self.p0[..sym_len]),
    });
    if emitted > 1 {
      out[1] = Some(FecParityFrame {
        group_id,
        parity_idx: 1,
        data_cnt,
        seq_li: self.seq_li,
        coded: Bytes::copy_from_slice(&self.p1[..sym_len]),
      });
    }
    self.reset_block();
    emitted
  }
}
