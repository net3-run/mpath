use super::{RecvBitmap, UNSET_NS};

/// Per-path receiver bookkeeping.
pub struct PathRecv {
  /// Sliding bitmap + overflow SACK/SkipSeq scoreboard.
  pub bm: RecvBitmap,
  /// When the oldest data of the pending ack arrived (ns relative to base).
  pub ack_from_ns: u64,
  /// Stamp of the most recent ack sent on this path (ns relative to base).
  pub last_ack_at_ns: u64,
  pub last_recv_ns: u64,
  /// Total datagrams received on this path.
  pub recv_pkt: u64,
  /// Total accepted data payload bytes received on this path.
  pub rx_byte: u64,
  /// Datagrams received with ECT(0) on this path.
  pub ect0_cnt: u64,
  /// Datagrams received with ECT(1) on this path.
  pub ect1_cnt: u64,
  /// Datagrams received with CE on this path.
  pub ce_cnt: u64,
  /// Cumulative data packets whose hole was repaired by FEC on this path.
  pub fec_recovered_cnt: u64,
  /// Counter used to keep periodic RTT-measuring clean ACKs on slow active paths.
  pub clean_ack_cnt: u32,
  /// Hole epoch at the time of that last SNACK.
  pub snack_hole_epoch: u32,
  /// `una` of the last emitted SNACK while holes remained open.
  pub snack_una: Option<u32>,
  /// Ack-eliciting datagrams received since the previous transmitted ACK.
  pub ack_eliciting_cnt: u16,
  /// Packets seen above the hole without filling it (early-NACK trigger).
  pub ooo_run: u8,
  /// Ack still owed for previously received data.
  pub ack_due: bool,
  /// Force immediate ACK emission (FIN, duplicate below una, window growth).
  pub ack_immediate: bool,
  /// Sender `path_slot` observed on packets arriving on this path.
  pub peer_slot: Option<u8>,
}

impl Default for PathRecv {
  fn default() -> Self {
    Self {
      bm: RecvBitmap::default(),
      ack_from_ns: UNSET_NS,
      last_ack_at_ns: UNSET_NS,
      last_recv_ns: UNSET_NS,
      recv_pkt: 0,
      rx_byte: 0,
      ect0_cnt: 0,
      ect1_cnt: 0,
      ce_cnt: 0,
      fec_recovered_cnt: 0,
      clean_ack_cnt: 0,
      snack_hole_epoch: 0,
      snack_una: None,
      ack_eliciting_cnt: 0,
      ooo_run: 0,
      ack_due: false,
      ack_immediate: false,
      peer_slot: None,
    }
  }
}
