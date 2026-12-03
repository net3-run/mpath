use std::{
  mem,
  time::{Duration, Instant},
};

use mpath_codec::Reader;

use super::{apply_rx_seq, data::on_data, fec::deliver_fec_recovered};
use crate::{
  error::Result,
  session::{
    MpSession, Role,
    rx_seq::{on_ack, on_skip_seq},
  },
  wire::{Frame, Header, Inbound, PING_ECHO_BIT, PacketKind, decode_frames},
};

/// Fallback path for rare control packets (`Hello`, `HelloAck`, `PathProbe`, `WindowUpdate`, `Ping`, `Close`).
pub(super) fn on_ctl_pkt(
  session: &mut MpSession,
  path_id: usize,
  header: Header,
  reader: &mut Reader<'_>,
  now: Instant,
) -> Result<usize> {
  let mut frame_li = mem::take(&mut session.sc.ctl_frame_li);
  if let Err(err) = decode_frames(header.kind, reader, &mut frame_li) {
    frame_li.clear();
    session.sc.ctl_frame_li = frame_li;
    return Err(err);
  }
  if frame_li.is_empty() {
    session.sc.ctl_frame_li = frame_li;
    return Ok(0);
  }
  // Reject unauthenticated or mismatched Hello/HelloAck before `apply_rx_seq`
  // mutates path state, idle timestamps, or `RecvBitmap`.
  let auth_ok = match frame_li.first() {
    Some(Inbound::Ctl(Frame::Hello(hello))) => {
      session.role() == Role::Server
        && !session.is_closed()
        && (!session.is_active() || hello.nonce == session.peer_nonce)
    }
    Some(Inbound::Ctl(Frame::HelloAck(hello_ack))) => {
      session.role() == Role::Client
        && !session.is_closed()
        && hello_ack.nonce_echo == session.nonce
    }
    _ => true,
  };
  if !auth_ok {
    frame_li.clear();
    session.sc.ctl_frame_li = frame_li;
    return Ok(0);
  }
  let is_unreliable_ctl = matches!(
    header.kind,
    PacketKind::PathProbe | PacketKind::PathProbeAck | PacketKind::ObservedAddr
  );
  let ack_eliciting = !matches!(
    header.kind,
    PacketKind::Hello
      | PacketKind::HelloAck
      | PacketKind::PathProbe
      | PacketKind::PathProbeAck
      | PacketKind::ObservedAddr
      | PacketKind::FecParity
  );
  apply_rx_seq(
    session,
    path_id,
    &header,
    is_unreliable_ctl,
    ack_eliciting,
    now,
  );
  let cnt = frame_li.len();
  let mut res = Ok(cnt);
  for frame in frame_li.drain(..) {
    let step = match frame {
      Inbound::Ctl(frame) => dispatch(session, path_id, header.pkt_seq, frame, now),
      Inbound::Data(data) => {
        let _ = on_data(session, path_id, data, now);
        Ok(())
      }
    };
    if let Err(err) = step {
      res = Err(err);
      break;
    }
  }
  frame_li.clear();
  session.sc.ctl_frame_li = frame_li;
  res
}

fn dispatch(
  session: &mut MpSession,
  path_id: usize,
  pkt_seq: u32,
  frame: Frame,
  now: Instant,
) -> Result<()> {
  match frame {
    Frame::Hello(hello) => {
      if session.role() == Role::Server {
        session.handle_hello(path_id, *hello, now)?;
      }
    }
    Frame::HelloAck(hello_ack) => {
      if session.handle_hello_ack(path_id, *hello_ack, pkt_seq, now)? {
        session.drop_handshake_flight();
      }
    }
    Frame::Ack(ack) => on_ack(session, path_id, &ack, now),
    Frame::PathProbe(probe) => {
      session.queue_ctl(
        path_id,
        PacketKind::PathProbeAck,
        Frame::PathProbeAck(probe.token),
      );
    }
    Frame::PathProbeAck(token) => on_probe_ack(session, path_id, token, now),
    Frame::WindowUpdate(wnd) => {
      if wnd > 0 {
        session.set_peer_wnd(wnd);
      }
      if let Some(path) = session.path_li.get_mut(path_id) {
        path.rcv.ack_immediate = true;
      }
    }
    Frame::Ping(ts_us) => {
      if (ts_us & PING_ECHO_BIT) == 0 {
        session.queue_ctl(
          path_id,
          PacketKind::Ping,
          Frame::Ping(ts_us | PING_ECHO_BIT),
        );
      } else {
        let now_ns = session.rel_ns(now);
        let echo_ts = ts_us & !PING_ECHO_BIT;
        let now_us = session.ts_us(now) & !PING_ECHO_BIT;
        let rtt_us = now_us.wrapping_sub(echo_ts) & !PING_ECHO_BIT;
        if let Some(path) = session.path_li.get_mut(path_id) {
          path.pmtud.note_small_probe_ack(echo_ts, now_ns);
          if echo_ts != 0 && rtt_us > 0 && rtt_us <= 60_000_000 {
            path
              .sensor
              .on_rtt(Duration::from_micros(u64::from(rtt_us)), now_ns);
          }
        }
      }
    }
    Frame::SkipSeq(skip) => on_skip_seq(session, path_id, skip),
    Frame::Close(reason) => {
      session.drop_handshake_flight();
      session.set_closed(reason);
      if let Some(path) = session.path_li.get_mut(path_id) {
        path.rcv.ack_immediate = true;
      }
    }
    Frame::ObservedAddr(addr) => {
      session.set_observed_addr(addr);
    }
    Frame::Datagram(payload) => {
      session.push_ready_dgram(payload);
    }
    Frame::FecParity(parity) => {
      if let Some(path) = session.path_li.get_mut(path_id)
        && !path.reliable
      {
        let mut recovered = mem::take(&mut session.sc.fec_recovered);
        recovered.clear();
        path.ensure_fec_dec().on_parity(&parity, &mut recovered);
        deliver_fec_recovered(session, path_id, &recovered, now);
        recovered.clear();
        session.sc.fec_recovered = recovered;
      }
    }
  }
  Ok(())
}

fn on_probe_ack(session: &mut MpSession, path_id: usize, token: u64, now: Instant) {
  let now_ns = session.rel_ns(now);
  let Some(path) = session.path_li.get_mut(path_id) else {
    return;
  };
  if token != 0 && path.probe_token == token {
    path.probe_token = 0;
    path.validated = true;
  }
  if let Some(size) = path.pmtud.on_ack(token, now_ns) {
    path.mtu = size;
  }
}
