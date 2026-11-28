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
  wire::{Header, PacketKind, SACK_MAX},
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
