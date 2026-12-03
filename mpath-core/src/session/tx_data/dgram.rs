use std::time::Instant;

use bytes::Bytes;

use super::{
  TX_PKT_MAX,
  ack::{ACK_RESERVE, take_built_ack, write_piggyback_ack},
};
use crate::{
  class::StreamClass,
  path::{SentBody, SentPacket},
  session::{
    MpSession,
    tx::{LaneBudget, TxOut, TxSink},
    tx_sched::{PathPick, best_path},
  },
  wire::{HEADER_LEN, Header, PacketKind},
};

pub(crate) fn flush_dgram<S: TxSink>(
  session: &mut MpSession,
  txo: &mut TxOut<S>,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) {
  if !session.is_active() || session.pending_dgram.is_empty() {
    return;
  }
  let max_live_mtu = session
    .path_li
    .iter()
    .filter(|p| p.state.is_live())
    .map(|p| usize::from(p.mtu).min(usize::from(session.peer_mtu())))
    .max()
    .unwrap_or(0);
  for _ in 0..TX_PKT_MAX {
    if txo.blocked() {
      return;
    }
    let Some(data) = session.pending_dgram.front() else {
      return;
    };
    let body_len = 3 + data.len();
    let need = HEADER_LEN + body_len;
    if max_live_mtu > 0 && max_live_mtu < need {
      session.pending_dgram.pop_front();
      continue;
    }
    let Some(path_id) = best_path(
      session,
      PathPick {
        class: StreamClass::Control,
        need,
        min_mtu: need,
        allow_hol: false,
      },
      now,
      now_ns,
      budget,
    ) else {
      return;
    };
    let path_mtu = usize::from(session.path_li[path_id].mtu).min(usize::from(session.peer_mtu()));
    let Some(data) = session.pending_dgram.pop_front() else {
      return;
    };
    let Ok(len_u16) = u16::try_from(data.len()) else {
      continue;
    };
    let has_ack = session.path_li[path_id].rcv.ack_due && path_mtu >= need + ACK_RESERVE;
    let (ack_ref, ack_has_holes) = take_built_ack(session, path_id, now, has_ack);
    let wire_cap = if has_ack {
      (need + ACK_RESERVE).min(path_mtu)
    } else {
      need
    };
    let conv = session.conv();
    let (seq, slot) = {
      let path = &session.path_li[path_id];
      (path.seq, path.slot)
    };
    let header = Header::new(PacketKind::Datagram, conv, seq).with_slot(slot);
    let mut encoded_ack = false;
    let emitted = session
      .emit_encoded(path_id, wire_cap, false, now, txo, |w| {
        header.encode(w)?;
        w.u8(PacketKind::Datagram.to_u8())?;
        w.u16_be(len_u16)?;
        w.buf(&data)?;
        encoded_ack = write_piggyback_ack(w, ack_ref.as_ref());
        Ok(())
      })
      .is_some();
    if let Some(ack) = ack_ref {
      session.sc.ack1 = ack;
    }
    if !emitted {
      session.pending_dgram.push_front(data);
      return;
    }
    let _ = session.path_li[path_id].next_seq();
    if encoded_ack {
      session.note_ack_sent(path_id, ack_has_holes, now_ns);
    }
    let size = need.min(u16::MAX as usize) as u16;
    if let Some(path) = session.path_li.get_mut(path_id) {
      path.spend_ctl(u64::try_from(body_len).unwrap_or(0));
      path
        .lane_of_mut(StreamClass::Control)
        .on_sent_at(u64::from(size), now);
      path.track_sent_at(
        seq,
        SentPacket::new(
          PacketKind::Datagram,
          StreamClass::Control,
          size,
          SentBody::Raw(Bytes::new()),
          now_ns,
        )
        .with_unreliable(),
        false,
      );
    }
  }
}
