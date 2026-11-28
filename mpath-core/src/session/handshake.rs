use std::time::Instant;

use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_codec::Writer;

use crate::{
  class::StreamClass,
  error::Result,
  path::{SentBody, SentPacket, UNSET_NS},
  session::{
    MpSession, Role, SessionState,
    tx::{TxOut, TxSink},
  },
  wire::{
    AckFrame, CAP_FEC, CAP_MTU_PROBE, CAP_MULTI_PATH, CloseReason, Frame, HEADER_LEN, Header,
    Hello, HelloAck, PacketKind, SkipSeq,
  },
};

/// Retransmission interval of un-acked handshake packets in nanoseconds (300ms).
pub(crate) const HELLO_RTX_NS: u64 = 300_000_000;
pub(crate) const HELLO_RTX_MAX: u8 = 10;

/// Peer facts learned from the handshake.
pub(crate) struct PeerIntro {
  pub nonce: [u8; 16],
  pub port_li: Vec<u16>,
  pub cap_bits: u32,
  pub mtu: u16,
  pub init_wnd: u64,
}

fn hello_frame(session: &MpSession) -> Hello {
  let mut cap_bits = CAP_MULTI_PATH | CAP_MTU_PROBE;
  if session.cfg.fec_parity_cnt > 0 {
    cap_bits |= CAP_FEC;
  }
  Hello {
    nonce: session.nonce_raw(),
    port_li: session.local_port_li.clone(),
    caps: cap_bits,
    mtu: session.cfg.mtu_clamped(session.cfg.mtu_max),
    init_wnd: session.cfg.recv_wnd_clamped().min(u32::MAX as u64) as u32,
    cc_mode: CongestionMode::Highspeed,
  }
}

fn hello_ack_frame(session: &MpSession, intro: &PeerIntro) -> HelloAck {
  let mut cap_bits = CAP_MULTI_PATH | CAP_MTU_PROBE;
  if session.cfg.fec_parity_cnt > 0 {
    cap_bits |= CAP_FEC;
  }
  HelloAck {
    nonce: session.nonce_raw(),
    nonce_echo: intro.nonce,
    conv_id: session.conv(),
    port_li: session.local_port_li.clone(),
    caps: cap_bits,
    mtu: session.cfg.mtu_clamped(session.cfg.mtu_max),
    init_wnd: session.cfg.recv_wnd_clamped().min(u32::MAX as u64) as u32,
    cc_mode: CongestionMode::Highspeed,
  }
}

impl MpSession {
  pub(crate) fn nonce_raw(&self) -> [u8; 16] {
    self.nonce
  }

  fn record_peer_port_li(&mut self, base_path_id: usize, port_li: &[u16]) {
    let Some(base) = self.path_li.get(base_path_id).map(|p| p.remote) else {
      return;
    };
    for &port in port_li {
      let mut addr = base;
      addr.port_hint = port;
      self.register_peer_addr(addr);
    }
  }

  pub(crate) fn ensure_hello<S: TxSink>(&mut self, now: Instant, txo: &mut TxOut<S>) {
    if self.state != SessionState::Handshaking || self.role != Role::Client {
      return;
    }
    for path_id in 0..self.path_li.len() {
      if self.path_li[path_id].flight.has_handshake() {
        continue;
      }
      let frame_li = [wrap_hello(&hello_frame(self))];
      let _ = self.send_control_packet(path_id, PacketKind::Hello, &frame_li, now, Some(txo));
    }
  }

  pub(crate) fn retransmit_hello<S: TxSink>(&mut self, now: Instant, txo: &mut TxOut<S>) {
    if self.state != SessionState::Handshaking {
      return;
    }
    let now_ns = self.rel_ns(now).min(UNSET_NS - 1);
    let timeout_ns = u64::try_from(self.cfg.handshake_timeout.as_nanos()).unwrap_or(u64::MAX);
    if now_ns > timeout_ns {
      self.close(CloseReason::Timeout, now);
      return;
    }
    for path_id in 0..self.path_li.len() {
      let due = {
        let path = &self.path_li[path_id];
        let Some((seq, sent)) = path.oldest_entry() else {
          continue;
        };
        if !sent.is_handshake() || now_ns.saturating_sub(sent.sent_ns) < HELLO_RTX_NS {
          continue;
        }
        if sent.nack_cnt >= HELLO_RTX_MAX {
          continue;
        }
        seq
      };
      let (sent, slot, wire_cap) = {
        let path = &mut self.path_li[path_id];
        let Some(sent) = path.take_sent(due) else {
          continue;
        };
        let wire_cap = usize::from(path.mtu).min(usize::from(self.peer_mtu)) + HEADER_LEN + 8;
        (sent, path.slot, wire_cap)
      };
      // Reuse the original wire seq: a lost first Hello must not leave a hole
      // below the receiver's cumulative `una`.
      let header = Header::new(PacketKind::Hello, 0, due).with_slot(slot);
      if self
        .emit_encoded(path_id, wire_cap, false, now, txo, |w| {
          header.encode(w)?;
          sent.body.encode_into(w)
        })
        .is_some()
      {
        let nack_cnt = sent.nack_cnt.saturating_add(1);
        let reinject = sent.reinject.saturating_add(1);
        let mut next_sent = sent.with_reinject(reinject, true);
        next_sent.nack_cnt = nack_cnt;
        next_sent.sent_ns = now_ns;
        if let Some(path) = self.path_li.get_mut(path_id) {
          path.track_sent(due, next_sent);
        }
      } else if let Some(path) = self.path_li.get_mut(path_id) {
        path.track_sent(due, sent);
        return;
      }
    }
  }

  pub(crate) fn handle_hello(&mut self, path_id: usize, hello: Hello, _now: Instant) -> Result<()> {
    let intro = PeerIntro {
      nonce: hello.nonce,
      port_li: hello.port_li,
      cap_bits: hello.caps,
      mtu: hello.mtu,
      init_wnd: u64::from(hello.init_wnd),
    };
    match self.state {
      SessionState::Handshaking => {
        self.peer_nonce = intro.nonce;
        self.peer_cap_bits = intro.cap_bits;
        self.peer_port_li = intro.port_li.clone();
        self.record_peer_port_li(path_id, &intro.port_li);
        self.peer_mtu = self.cfg.mtu_clamped(intro.mtu);
        self.peer_wnd = intro.init_wnd.clamp(
          u64::from(self.cfg.mtu_clamped(self.cfg.mtu_base)),
          self.cfg.max_wnd_clamped(),
        );
        self.state = SessionState::Active;
        if (intro.cap_bits & CAP_FEC) != 0 {
          for path in &mut self.path_li {
            if !path.reliable {
              let _ = path.ensure_fec_dec();
            }
          }
        }
        let frame = wrap_hello_ack(&hello_ack_frame(self, &intro));
        self.queue_ctl(path_id, PacketKind::HelloAck, frame);
        if let Some(remote) = self.path_li.get(path_id).map(|p| p.remote)
          && remote.port_hint != 0
        {
          self.announce_observed_addr(path_id, remote);
        }
      }
      SessionState::Active => {
        if intro.nonce == self.peer_nonce {
          let frame = wrap_hello_ack(&hello_ack_frame(self, &intro));
          self.queue_ctl(path_id, PacketKind::HelloAck, frame);
        }
      }
      SessionState::Closed(_) => {}
    }
    Ok(())
  }

  pub(crate) fn handle_hello_ack(
    &mut self,
    path_id: usize,
    hello_ack: HelloAck,
    pkt_seq: u32,
    _now: Instant,
  ) -> Result<bool> {
    if self.role != Role::Client || matches!(self.state, SessionState::Closed(_)) {
      return Ok(false);
    }
    if hello_ack.nonce_echo != self.nonce {
      return Ok(false);
    }
    let established = self.state == SessionState::Handshaking;
    if established {
      self.conv = hello_ack.conv_id;
      self.peer_nonce = hello_ack.nonce;
      self.peer_cap_bits = hello_ack.caps;
      self.record_peer_port_li(path_id, &hello_ack.port_li);
      self.peer_port_li = hello_ack.port_li;
      self.peer_mtu = self.cfg.mtu_clamped(hello_ack.mtu);
      self.peer_wnd = u64::from(hello_ack.init_wnd).clamp(
        u64::from(self.cfg.mtu_clamped(self.cfg.mtu_base)),
        self.cfg.max_wnd_clamped(),
      );
      self.state = SessionState::Active;
      if (hello_ack.caps & CAP_FEC) != 0 {
        for path in &mut self.path_li {
          if !path.reliable {
            let _ = path.ensure_fec_dec();
          }
        }
      }
      if let Some(path) = self.path_li.get_mut(path_id) {
        // A retransmitted HelloAck may use a fresh wire seq; skip the
        // control-only gap so the first data packet can advance `una`.
        path.rcv.bm.skip_through(pkt_seq);
        path.rcv.ack_due = true;
        path.rcv.ack_immediate = true;
      }
    }
    Ok(established)
  }

  pub(crate) fn emit_encoded<S, E>(
    &mut self,
    path_id: usize,
    wire_cap: usize,
    copy_raw: bool,
    now: Instant,
    txo: &mut TxOut<S>,
    encode: E,
  ) -> Option<(usize, Option<Bytes>)>
  where
    S: TxSink,
    E: FnOnce(&mut Writer<'_>) -> Result<()>,
  {
    if txo.blocked() || path_id >= self.path_li.len() {
      return None;
    }
    let Some(dst) = txo.sink.acquire(path_id, wire_cap) else {
      txo.mark_blocked();
      return None;
    };
    if dst.len() < wire_cap {
      txo.sink.abort(path_id);
      return None;
    }
    let mut w = Writer::new(&mut dst[..wire_cap]);
    let res = encode(&mut w);
    let len = w.position();
    if res.is_err() {
      txo.sink.abort(path_id);
      return None;
    }
    if self.role == Role::Server {
      let path = &self.path_li[path_id];
      if !path.validated
        && path.tx_unverified.saturating_add(len as u64) > path.rx_unverified.saturating_mul(3)
      {
        txo.sink.abort(path_id);
        return None;
      }
    }
    let raw = copy_raw.then(|| Bytes::copy_from_slice(&dst[HEADER_LEN..len]));
    if txo.sink.commit(path_id, len) {
      txo.cnt += 1;
      self.last_xmit = now;
      if self.role == Role::Server {
        let path = &mut self.path_li[path_id];
        if !path.validated {
          path.tx_unverified = path.tx_unverified.saturating_add(len as u64);
        }
      }
      Some((len, raw))
    } else {
      txo.mark_blocked();
      None
    }
  }

  pub(crate) fn send_ack_packet<S: TxSink>(
    &mut self,
    path_id: usize,
    ack: &mut AckFrame,
    skip_li: &[SkipSeq],
    now: Instant,
    txo: &mut TxOut<S>,
  ) -> bool {
    let eliciting = !skip_li.is_empty();
    let now_ns = self.rel_ns(now).min(UNSET_NS - 1);
    let conv = self.conv();
    let (seq, slot, wire_cap) = {
      let Some(path) = self.path_li.get(path_id) else {
        return false;
      };
      let seq = if eliciting { path.seq } else { 0 };
      let wire_cap = HEADER_LEN + usize::from(path.mtu);
      (seq, path.slot, wire_cap)
    };
    // A full 250-range SACK can exceed a 1200-byte path once varints use
    // multiple bytes. Trim before encoding so a cumulative ACK always goes out.
    let skip_len = skip_li.len().saturating_mul(1 + 5);
    let body_budget = wire_cap.saturating_sub(HEADER_LEN + 1 + skip_len);
    let _ = ack.trim_sack_to_fit(body_budget);
    let header = Header::new(PacketKind::Ack, conv, seq).with_slot(slot);
    let Some((total_len, raw_opt)) =
      self.emit_encoded(path_id, wire_cap, eliciting, now, txo, |w| {
        header.encode(w)?;
        w.u8(PacketKind::Ack.to_u8())?;
        ack.encode(w)?;
        for &skip in skip_li {
          w.u8(10)?;
          skip.encode(w)?;
        }
        Ok(())
      })
    else {
      return false;
    };
    if eliciting {
      let body_len = total_len.saturating_sub(HEADER_LEN);
      let raw = raw_opt.unwrap_or_default();
      let size = body_len.min(u16::MAX as usize) as u16;
      if let Some(path) = self.path_li.get_mut(path_id) {
        let _ = path.next_seq();
        path.track_sent_at(
          seq,
          SentPacket::new(
            PacketKind::Ack,
            StreamClass::Control,
            size,
            SentBody::Raw(raw),
            now_ns,
          ),
          false,
        );
      }
      // The packet is lossy: remember each retirement until the peer's `una`
      // proves it arrived, then retry it like any other reliable control.
      for &skip in skip_li {
        self.note_skip_sent(skip);
      }
    }
    true
  }

  pub(crate) fn send_control_packet<S: TxSink>(
    &mut self,
    path_id: usize,
    kind: PacketKind,
    frame_li: &[Frame],
    now: Instant,
    txo: Option<&mut TxOut<S>>,
  ) -> bool {
    let Some(txo) = txo else {
      self.queue_ctl_li(path_id, kind, frame_li.to_vec());
      return false;
    };
    let now_ns = self.rel_ns(now).min(UNSET_NS - 1);
    let conv = self.conv();
    let eliciting = kind != PacketKind::PathProbe
      && kind != PacketKind::PathProbeAck
      && frame_li.iter().any(Frame::ack_eliciting);
    let (seq, slot, wire_cap) = {
      let Some(path) = self.path_li.get(path_id) else {
        return false;
      };
      let seq = if eliciting { path.seq } else { 0 };
      let wire_cap = if kind == PacketKind::PathProbe {
        usize::from(self.path_mtu_ceiling(path))
      } else {
        HEADER_LEN + usize::from(path.mtu)
      };
      (seq, path.slot, wire_cap)
    };
    let header = Header::new(kind, conv, seq).with_slot(slot);
    let handshake = matches!(kind, PacketKind::Hello | PacketKind::HelloAck);
    let Some((total_len, raw_opt)) =
      self.emit_encoded(path_id, wire_cap, eliciting, now, txo, |w| {
        header.encode(w)?;
        for frame in frame_li {
          let saved = w.position();
          if let Err(err) = frame.encode(w) {
            if saved <= HEADER_LEN {
              return Err(err);
            }
            w.rewind(saved);
            break;
          }
        }
        Ok(())
      })
    else {
      return false;
    };
    if eliciting {
      let body_len = total_len.saturating_sub(HEADER_LEN);
      let raw = raw_opt.unwrap_or_default();
      let size = body_len.min(u16::MAX as usize) as u16;
      if handshake {
        self.handshake_flight_live = true;
      }
      if let Some(path) = self.path_li.get_mut(path_id) {
        let _ = path.next_seq();
        let mut pkt = SentPacket::new(kind, StreamClass::Control, size, SentBody::Raw(raw), now_ns);
        if handshake {
          pkt = pkt.with_handshake();
          path.track_sent(seq, pkt);
        } else {
          path.track_sent_at(seq, pkt, false);
        }
      }
    }
    true
  }

  pub(crate) fn drop_handshake_flight(&mut self) {
    if !self.handshake_flight_live {
      return;
    }
    for path in &mut self.path_li {
      path.flight.drop_handshake();
    }
    self.handshake_flight_live = false;
  }
}

fn wrap_hello(frame: &Hello) -> Frame {
  Frame::Hello(Box::new(frame.clone()))
}

fn wrap_hello_ack(frame: &HelloAck) -> Frame {
  Frame::HelloAck(Box::new(frame.clone()))
}
