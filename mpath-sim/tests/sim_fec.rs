//! FEC end-to-end simulation: Gilbert-Elliott burst loss plus i.i.d. random
//! loss over a bounded DropTail bottleneck queue, driven through the real
//! `MpSession` pair. Asserts byte-exact delivery, bounded overhead, no stranded
//! SACK hole, and that the adaptive `(K, R)` ladder actually responds.

use std::{net::Ipv4Addr, time::Duration};

use aok::{OK, Void, anyhow};
use bytes::Bytes;
use ctor::ctor;
use ihash::hash64;
use log_init::init as init_log;
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass,
  wire::{PacketKind, SACK_MAX},
};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_sessions};

#[ctor(unsafe)]
fn _log_init() {
  init_log();
}

fn make_payload(len: usize, seed: u64) -> Vec<u8> {
  let mut out = Vec::with_capacity(len);
  let mut x = seed;
  while out.len() < len {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let b = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = b.len().min(len - out.len());
    out.extend_from_slice(&b[..take]);
  }
  out
}

const PAYLOAD_BYTE: usize = 2 * 1024 * 1024;
/// A wire hole may wait for RACK/PTO or a parity block, but never freezes.
const STALL_MAX: Duration = Duration::from_secs(3);

#[test]
fn ge_burst_and_random_loss_fec_end_to_end() -> Void {
  let world = SimWorld::new(0x0020_2901);
  // Sender: bounded 1 MB/s queue with 2% random loss plus Gilbert-Elliott
  // bursts (enter 2%, stay 60% -> ~4.8% stationary bad state, mean run ~2.5).
  // The receiver direction stays clean so ACK feedback is not lost.
  let lossy = LinkProfile {
    prop_delay: Duration::from_millis(15),
    bw_bps: 1_000_000,
    queue_byte_cap: 64 * 1024,
    loss_ppm: 20_000,
    ge_enter_ppm: 20_000,
    ge_stay_ppm: 600_000,
    ..Default::default()
  };
  let clean = LinkProfile {
    prop_delay: Duration::from_millis(15),
    ..Default::default()
  };
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 61),
    lossy,
  );
  let n_b = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 62),
    clean,
  );
  let cli_link = world.bind_socket(n_a, false, 64000)?;
  let srv_link = world.bind_socket(n_b, false, 65000)?;
  let srv_addr = world.node_pub_addr(n_b, LinkKind::UdpV4, 65000);
  world.enable_trace();

  let cfg = MpConfig {
    fec_group_len: 8,
    fec_parity_cnt: 1,
    ..Default::default()
  };
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![64000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![65000], t0)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, t0)?;
  let cli_li = [cli_link];
  let srv_li = [srv_link];
  let step = Duration::from_millis(2);

  while !cli.is_active() || !srv.is_active() {
    if world.elapsed() > Duration::from_secs(10) {
      return Err(anyhow!("handshake stalled at {:?}", world.elapsed()));
    }
    drive_sessions(&world, &mut cli, &mut srv, &cli_li, &srv_li, step);
  }

  let payload = make_payload(PAYLOAD_BYTE, 0xFEC0_2901);
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  let mut sent_off = 0usize;
  let mut rx = Vec::with_capacity(payload.len());
  let mut fin = false;
  let mut last_una = 0u32;
  let mut last_una_at = Duration::ZERO;
  let mut max_stall = Duration::ZERO;

  while !fin {
    let now = world.elapsed();
    if now > Duration::from_secs(90) {
      return Err(anyhow!(
        "FEC transfer stalled at {now:?}: got {}/{} una={}",
        rx.len(),
        payload.len(),
        srv.debug_una(0)
      ));
    }
    while sent_off < payload.len() {
      let end = (sent_off + 64 * 1024).min(payload.len());
      if cli
        .queue_send(stream, Bytes::copy_from_slice(&payload[sent_off..end]))
        .is_err()
      {
        break;
      }
      sent_off = end;
      if sent_off == payload.len() {
        cli.finish_stream(stream)?;
      }
    }
    drive_sessions(&world, &mut cli, &mut srv, &cli_li, &srv_li, step);
    while let Some(chunk) = srv.poll_chunk() {
      rx.extend_from_slice(&chunk.data);
      fin |= chunk.fin;
    }
    let una = srv.debug_una(0);
    if una != last_una {
      last_una = una;
      last_una_at = now;
    } else if now > Duration::from_secs(1) {
      max_stall = max_stall.max(now.saturating_sub(last_una_at));
    }
  }

  assert_eq!(rx.len(), payload.len(), "byte count mismatch");
  assert_eq!(hash64(&rx), hash64(&payload), "payload hash mismatch");
  assert_eq!(rx, payload, "payload differs");
  assert!(
    max_stall <= STALL_MAX,
    "cumulative una stalled for {max_stall:?} (permanent SACK hole)"
  );
  assert!(
    srv.debug_una(0) > SACK_MAX as u32,
    "una never advanced past SACK_MAX: {}",
    srv.debug_una(0)
  );
  assert!(
    world.node_stat(n_a).drop_random > 0,
    "GE/random loss profile never dropped a packet"
  );

  let trace = world.take_trace();
  let mut data_pkt = 0u64;
  let mut data_byte = 0u64;
  let mut parity_pkt = 0u64;
  let mut parity_byte = 0u64;
  for pkt in trace.iter().filter(|p| p.node_id == n_a) {
    match pkt.kind {
      PacketKind::Data => {
        data_pkt += 1;
        data_byte += pkt.len as u64;
      }
      PacketKind::FecParity => {
        parity_pkt += 1;
        parity_byte += pkt.len as u64;
        assert_eq!(
          pkt.pkt_seq, 0,
          "parity packet consumed a reliable wire sequence number"
        );
      }
      _ => {}
    }
  }
  assert!(data_pkt > 0, "no data packets traced");
  assert!(parity_pkt > 0, "FEC never emitted parity");

  // Adaptive ladder reacted to real recovery demand.
  let (k, r, level) = cli
    .debug_fec_parity(0)
    .expect("FEC-enabled sender must own an encoder");
  let recovered = srv.debug_fec_recovered(0);
  eprintln!(
    "[sim] fec ge+random: data={data_pkt}pk/{data_byte}B parity={parity_pkt}pk/{parity_byte}B \
     overhead={:.1}% recovered={recovered} (K,R,level)=({k},{r},{level}) stall={max_stall:?}",
    parity_byte as f64 * 100.0 / data_byte as f64
  );
  assert!(recovered > 0, "parity never repaired a hole");
  assert!(
    level >= 1,
    "recovery demand did not raise the parity ladder (level={level})"
  );
  assert!(r >= 2, "adaptive parity stayed at the configured R={r}");
  assert!(k <= 8, "adaptive block length widened to K={k}");

  // Overhead is bounded. The densest adaptive step is `R == K` (100% of the
  // data symbols), but the ladder only reaches it under sustained loss, and the
  // measured parity share stays well below that. Retransmissions and headers
  // keep the data lane around 1.16x the payload, so the whole wire must stay
  // under 1.8x even with the densest parity step active.
  assert!(
    parity_byte * 5 <= data_byte * 3,
    "parity overhead above 60% of data: {parity_byte} vs {data_byte}"
  );
  assert!(
    data_byte + parity_byte <= payload.len() as u64 * 9 / 5,
    "wire overhead above 1.8x payload: {}",
    data_byte + parity_byte
  );
  OK
}
