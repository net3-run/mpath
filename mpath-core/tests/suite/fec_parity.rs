//! Regression: FEC parity must not consume reliable wire sequence numbers.
//!
//! Allocating `path.seq` for parity left a permanent hole in the receiver
//! bitmap for every parity packet. Once more than `SACK_MAX` holes accumulated
//! the cumulative `una` could no longer advance and the send window deadlocked.

use std::{
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result, Void};
use bytes::Bytes;
use mpath_codec::Reader;
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass,
  wire::{AckFrame, Header, PacketKind, SACK_MAX},
};
use mpath_link::LinkAddr;

fn test_addr(port: u16) -> LinkAddr {
  LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port))
}

fn pair(now: Instant, cfg: MpConfig) -> Result<(MpSession, MpSession)> {
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![40201], now)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![40202], now)?;
  cli.add_path(0, test_addr(40202), now)?;
  srv.add_path(0, test_addr(40201), now)?;
  let mut pkt_li = Vec::new();
  cli.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, now)?;
  }
  srv.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(0, &pkt, now)?;
  }
  assert!(cli.is_active() && srv.is_active());
  // Drain handshake-settled controls so both queues start clean.
  cli.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, now)?;
  }
  srv.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(0, &pkt, now)?;
  }
  Ok((cli, srv))
}

fn header_of(pkt: &[u8]) -> Option<Header> {
  let mut r = Reader::new(pkt);
  Header::decode(&mut r).ok()
}

fn ack_of(pkt: &[u8]) -> Option<AckFrame> {
  let mut r = Reader::new(pkt);
  let hdr = Header::decode(&mut r).ok()?;
  if hdr.kind != PacketKind::Ack || r.u8().ok()? != PacketKind::Ack.to_u8() {
    return None;
  }
  AckFrame::decode(&mut r).ok()
}

#[test]
fn parity_recovery_feedback_raises_sender_parity() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig {
    fec_group_len: 8,
    fec_parity_cnt: 1,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = pair(t0, cfg)?;
  let total = 600_000usize;
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from(vec![0x3c; total]))?;
  cli.finish_stream(stream)?;

  let mut data_seen = 0usize;
  let mut dropped = 0usize;
  let mut parity_cnt = 0usize;
  let mut ack_recovered_max = 0u64;
  let mut got = 0usize;
  let mut now = t0;
  let mut pkt_li = Vec::new();
  for _ in 0..20_000 {
    now += Duration::from_millis(1);
    cli.poll_transmit(now, &mut |_, buf| {
      pkt_li.push(buf.to_vec());
      buf.len()
    });
    for pkt in pkt_li.drain(..) {
      if let Some(hdr) = header_of(&pkt) {
        match hdr.kind {
          PacketKind::Data => {
            // One deterministic loss per five data packets; with K=8 most
            // blocks carry one or two holes, which parity can repair.
            data_seen += 1;
            if data_seen % 5 == 0 {
              dropped += 1;
              continue;
            }
          }
          PacketKind::FecParity => {
            parity_cnt += 1;
            assert_eq!(hdr.pkt_seq, 0, "parity consumed a reliable wire seq");
          }
          _ => {}
        }
      }
      srv.on_datagram(0, &pkt, now)?;
    }
    srv.poll_transmit(now, &mut |_, buf| {
      pkt_li.push(buf.to_vec());
      buf.len()
    });
    for pkt in pkt_li.drain(..) {
      if let Some(ack) = ack_of(&pkt) {
        ack_recovered_max = ack_recovered_max.max(ack.fec_recovered_cnt);
      }
      cli.on_datagram(0, &pkt, now)?;
    }
    while let Some(chunk) = srv.poll_chunk() {
      got += chunk.data.len();
    }
    if got == total {
      break;
    }
  }

  assert_eq!(got, total, "stream stalled: {got}/{total} bytes delivered");
  assert!(dropped > 0, "test setup must drop data packets");
  assert!(parity_cnt > 0, "test setup must emit parity");

  // Receiver repaired real holes and reports them cumulatively on the wire.
  let recovered = srv.debug_fec_recovered(0);
  assert!(
    recovered > 0,
    "parity repaired nothing, feedback stays silent"
  );
  assert!(
    recovered <= dropped as u64,
    "recovered {recovered} exceeds {dropped} dropped data packets"
  );
  assert!(
    ack_recovered_max > 0,
    "ACK never carried the recovered-parity counter"
  );

  // Sender adapted: parity rose above the configured ratio, staying at or
  // below the parity cap and never widening the block.
  let (k, r, level) = cli
    .debug_fec_parity(0)
    .expect("FEC-enabled sender path must own an encoder");
  assert!(
    level >= 1,
    "recovery demand did not raise the parity ladder"
  );
  assert_eq!(r, 2, "adaptive parity must add the spare P1 symbol");
  assert!(
    u32::from(r) * 1_000_000 / u32::from(k) <= 400_000,
    "density must track measured loss instead of the densest step (K={k})"
  );
  OK
}

#[test]
fn parity_beyond_sack_max_does_not_deadlock_the_window() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig {
    fec_group_len: 1,
    fec_parity_cnt: 1,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = pair(t0, cfg)?;
  let total = 600_000usize;
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from(vec![0x5a; total]))?;
  cli.finish_stream(stream)?;

  let mut parity_cnt = 0usize;
  let mut got = 0usize;
  let mut now = t0;
  let mut pkt_li = Vec::new();
  for _ in 0..10_000 {
    now += Duration::from_millis(1);
    cli.poll_transmit(now, &mut |_, buf| {
      pkt_li.push(buf.to_vec());
      buf.len()
    });
    for pkt in pkt_li.drain(..) {
      if let Some(hdr) = header_of(&pkt)
        && hdr.kind == PacketKind::FecParity
      {
        parity_cnt += 1;
        assert_eq!(hdr.pkt_seq, 0, "parity consumed a reliable wire seq");
      }
      srv.on_datagram(0, &pkt, now)?;
    }
    srv.poll_transmit(now, &mut |_, buf| {
      pkt_li.push(buf.to_vec());
      buf.len()
    });
    for pkt in pkt_li.drain(..) {
      cli.on_datagram(0, &pkt, now)?;
    }
    while let Some(chunk) = srv.poll_chunk() {
      got += chunk.data.len();
    }
    if got == total && parity_cnt > SACK_MAX {
      break;
    }
  }

  assert_eq!(got, total, "stream stalled: {got}/{total} bytes delivered");
  assert!(
    parity_cnt > SACK_MAX,
    "regression needs more than {SACK_MAX} parity frames, saw {parity_cnt}"
  );
  assert!(
    srv.debug_una(0) > SACK_MAX as u32,
    "cumulative una failed to advance past SACK_MAX: {}",
    srv.debug_una(0)
  );
  OK
}
