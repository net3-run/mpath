use std::time::{Duration, Instant};

use ihash::{HashSet, HashSetExt};

use super::{MpSession, RATE_WIN};
use crate::{
  class::StreamClass,
  stats::{PathStat, SessionStats},
  stream::Stream,
  wire::SkipSeq,
};

/// Debug flight snapshot: `(cnt, bytes, rtx_len, peer_wnd_used, peer_wnd,
/// seq_min, seq_max, stuck_len, tx_order_cnt)`.
pub type FlightDebug = (usize, u64, usize, u64, u64, u32, u32, u128, usize);

impl MpSession {
  /// Debug: flight-table size, retained bytes, reinject queue length plus
  /// the peer-window charge state and seq bounds.
  #[must_use]
  pub fn debug_flight(&self, _now: Instant) -> FlightDebug {
    let cnt: usize = self.path_li.iter().map(|p| p.flight.len()).sum();
    let byte = self.path_li.iter().map(|p| p.flight.total_byte()).sum();
    let tx_order_cnt = cnt;
    let mut seq_min: Option<u32> = None;
    let mut seq_max: Option<u32> = None;
    let mut stuck_len = 0u128;
    for path in &self.path_li {
      stuck_len += path.flight.len() as u128;
      if !path.flight.is_empty() {
        let (pmin, pmax) = path.flight.seq_bounds();
        seq_min = Some(seq_min.map_or(pmin, |cur| cur.min(pmin)));
        seq_max = Some(seq_max.map_or(pmax, |cur| cur.max(pmax)));
      }
    }
    (
      cnt,
      byte,
      self.rtx_li.len(),
      self.peer_wnd_used,
      self.peer_wnd,
      seq_min.unwrap_or(0),
      seq_max.unwrap_or(0),
      stuck_len,
      tx_order_cnt,
    )
  }

  /// Debug: whether the path slot is retired and waiting for a replacement.
  #[must_use]
  pub fn debug_path_retired(&self, path_id: usize) -> bool {
    self.path_li.get(path_id).is_some_and(|p| p.retired)
  }

  /// Debug: wire slot id of one path.
  #[must_use]
  pub fn debug_path_slot(&self, path_id: usize) -> Option<u8> {
    self.path_li.get(path_id).map(|p| p.slot)
  }

  /// Debug: receiver una of one path.
  #[must_use]
  pub fn debug_una(&self, path_id: usize) -> u32 {
    self.path_li.get(path_id).map_or(0, |p| p.rcv.bm.una())
  }

  /// Debug: congestion modes of `(lane[0], lane[1])` on `path_id`.
  #[must_use]
  pub fn debug_lane_mode(
    &self,
    path_id: usize,
  ) -> Option<(mpath_cc::CongestionMode, mpath_cc::CongestionMode)> {
    self
      .path_li
      .get(path_id)
      .map(|p| (p.lane[0].mode(), p.lane[1].mode()))
  }

  /// Debug: total queued reassembly blocks across all streams.
  #[must_use]
  pub fn debug_block_cnt(&self) -> usize {
    self.stream_of.values().map(Stream::block_cnt).sum()
  }

  /// Debug: `(K, R, adapt_level)` of the path's adaptive FEC encoder.
  #[must_use]
  pub fn debug_fec_parity(&self, path_id: usize) -> Option<(u8, u8, u8)> {
    self
      .path_li
      .get(path_id)
      .and_then(|p| p.fec_enc.as_ref())
      .map(|enc| (enc.group_len(), enc.parity_cnt(), enc.adapt_level()))
  }

  /// Debug: cumulative data packets repaired by FEC on `path_id`.
  #[must_use]
  pub fn debug_fec_recovered(&self, path_id: usize) -> u64 {
    self
      .path_li
      .get(path_id)
      .map_or(0, |p| p.rcv.fec_recovered_cnt)
  }

  /// Debug: `(tracked retirements, dedupe keys)` for the `SkipSeq` retry table.
  /// The key count must always mirror the retirement count.
  #[must_use]
  pub fn debug_skip_state(&self) -> (usize, usize) {
    (self.skip_pending.len(), self.skip_seen.len())
  }

  /// Debug: true when the retirement table holds a duplicate `(slot, seq)`.
  #[must_use]
  pub fn debug_skip_duplicate(&self) -> bool {
    let mut key_li = HashSet::with_capacity(self.skip_pending.len());
    self
      .skip_pending
      .iter()
      .any(|p| !key_li.insert(super::skip_key(p.skip)))
  }

  /// Debug: note an emitted retirement exactly as the transmit path does.
  #[doc(hidden)]
  pub fn debug_skip_note(&mut self, slot: u8, seq: u32) {
    self.note_skip_sent(SkipSeq { slot, seq });
  }

  /// Debug: apply the peer's cumulative `una` for `slot`.
  #[doc(hidden)]
  pub fn debug_skip_confirm(&mut self, slot: u8, una: u32) {
    self.confirm_skip(slot, una);
  }

  /// Appends one [`PathStat`] per registered path to `out`, reusing its capacity.
  pub fn path_stat_into(&self, out: &mut Vec<PathStat>) {
    out.clear();
    out.reserve(self.path_li.len());
    for path in &self.path_li {
      let high = &path.lane[0];
      let smooth = &path.lane[1];
      out.push(PathStat {
        link_idx: path.link_idx,
        slot: path.slot,
        state: path.state,
        reliable: path.reliable,
        ipv6: path.ipv6,
        remote: path.remote,
        srtt_us: path.sensor.srtt_us(),
        loss_ppm: high.loss_ppm().max(smooth.loss_ppm()),
        cwnd: high.cwnd().saturating_add(smooth.cwnd()),
        inflight: high.inflight().saturating_add(smooth.inflight()),
        delivered: path.delivered,
        rx_byte: path.rcv.rx_byte,
        mtu: path.mtu,
      });
    }
  }

  /// Aggregate statistics snapshot.
  #[must_use]
  pub fn stats(&self) -> SessionStats {
    let mut st = SessionStats {
      state: Some(self.state),
      conv_id: self.conv,
      path_cnt: self.path_li.len(),
      retransmit_pkt_cnt: self.retransmit_pkt_cnt,
      ..SessionStats::default()
    };
    let mut srtt: Option<Duration> = None;
    for path in &self.path_li {
      if path.state.is_live() {
        st.active_path_cnt += 1;
      }
      let high = &path.lane[0];
      let smooth = &path.lane[1];
      st.cwnd = st
        .cwnd
        .saturating_add(high.cwnd())
        .saturating_add(smooth.cwnd());
      st.inflight = st
        .inflight
        .saturating_add(high.inflight())
        .saturating_add(smooth.inflight());
      st.delivery_rate_bps += path.sensor.bw_bps();
      st.pacing_rate_bps = st.pacing_rate_bps.saturating_add(high.pacing_rate());
      let p_srtt = path.sensor.srtt();
      if !p_srtt.is_zero() {
        srtt = Some(match srtt {
          Some(cur) if cur <= p_srtt => cur,
          _ => p_srtt,
        });
      }
      st.queue_delay = st.queue_delay.max(path.sensor.queue_delay());
      st.loss_ppm = st.loss_ppm.max(high.loss_ppm().max(smooth.loss_ppm()));
    }
    st.srtt = srtt.unwrap_or_default();
    st.buffered = self.total_rx_buffered;
    st.send_queue = self.pending_tx_byte_by_class.iter().sum();
    st
  }

  /// App-limited when neither fresh stream data nor reinject work exists for
  /// a class, shielding the bandwidth model from idle stretches.
  pub(crate) fn app_limited(&self, class: StreamClass) -> bool {
    if !self.rtx_li.is_empty() {
      return false;
    }
    self.pending_tx_byte_by_class[class as usize] == 0
  }

  /// Advertised receive window: configured ceiling minus buffered bytes.
  pub(crate) fn advertised_wnd(&self) -> u64 {
    self
      .cfg
      .recv_wnd_clamped()
      .saturating_sub(self.total_rx_buffered)
      .saturating_sub(self.total_rx_meta)
      .max(u64::from(self.cfg.mtu_clamped(self.cfg.mtu_base)))
  }

  pub(crate) fn push_rate_byte(&mut self, len: usize, now: Instant) {
    self.rate_byte += len as u64;
    let dt = now.saturating_duration_since(self.rate_at);
    if dt >= RATE_WIN {
      let us = dt.as_micros() as u64;
      let sample = self.rate_byte.saturating_mul(1_000_000) / us.max(1);
      self.rate_bps = if self.rate_bps == 0 {
        sample
      } else {
        (self.rate_bps + sample) / 2
      };
      self.rate_byte = 0;
      self.rate_at = now;
    }
  }
}
