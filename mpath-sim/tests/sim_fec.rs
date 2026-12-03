//! FEC end-to-end simulation: Gilbert-Elliott burst loss plus i.i.d. random
//! loss over a bounded DropTail bottleneck queue, driven through the real
//! `MpSession` pair. Asserts byte-exact delivery, bounded overhead, no stranded
//! SACK hole, and that the adaptive `(K, R)` ladder actually responds.

mod common;

use std::{net::Ipv4Addr, time::Duration};

use aok::{OK, Void, anyhow};
use bytes::Bytes;
use common::{make_payload, pump_handshake, setup_pair};
use ctor::ctor;
use ihash::hash64;
use log_init::init as init_log;
use mpath_core::{
  MpConfig, StreamClass,
  wire::{PacketKind, SACK_MAX},
};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

#[ctor(unsafe)]
fn _log_init() {
  init_log();
}

const PAYLOAD_BYTE: usize = 2 * 1024 * 1024;
/// A wire hole may wait for RACK/PTO or a parity block, but never freezes.
const STALL_MAX: Duration = Duration::from_secs(3);

#[test]
fn ge_burst_and_random_loss_fec_end_to_end() -> Void {
  // 2% random loss plus Gilbert-Elliott bursts (enter 2%, stay 60% -> ~4.8%
  // stationary bad state, mean run ~2.5 packets).
  run_loss_case(
    "ge+random",
    0x0020_2901,
    LinkProfile {
      prop_delay: Duration::from_millis(15),
      bw_bps: 1_000_000,
      queue_byte_cap: 64 * 1024,
      loss_ppm: 20_000,
      ge_enter_ppm: 20_000,
      ge_stay_ppm: 600_000,
      ..Default::default()
    },
    1,
    2,
    160,
  )
}

/// Loss well past the parity budget: the 16% bad state with a mean run of five
/// packets exceeds the two-parity block by construction, so recovery has to
/// come from retransmission while the ladder keeps overhead bounded.
#[test]
fn heavy_burst_loss_still_delivers_with_bounded_overhead() -> Void {
  run_loss_case(
    "heavy-burst",
    0x0020_2902,
    LinkProfile {
      prop_delay: Duration::from_millis(15),
      bw_bps: 1_000_000,
      queue_byte_cap: 64 * 1024,
      loss_ppm: 50_000,
      ge_enter_ppm: 40_000,
      ge_stay_ppm: 800_000,
      ..Default::default()
    },
    1,
    2,
    230,
  )
}

fn run_loss_case(
  name: &str,
  seed: u64,
  lossy: LinkProfile,
  min_level: u8,
  min_r: u8,
  wire_pct: u64,
) -> Void {
  let world = SimWorld::new(seed);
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
  world.enable_trace();

  let cfg = MpConfig {
    fec_group_len: 8,
    fec_parity_cnt: 1,
    ..Default::default()
  };
  let mut pair = setup_pair(&world, n_a, n_b, &[64000], &[65000], cfg)?;
  let step = Duration::from_millis(2);
  pump_handshake(&world, &mut pair, Duration::from_secs(10))?;

  let payload = make_payload(PAYLOAD_BYTE, 0xFEC0_2901);
  let stream = pair.cli.open_stream(StreamClass::Highspeed, true);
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
        pair.srv.debug_una(0)
      ));
    }
    while sent_off < payload.len() {
      let end = (sent_off + 64 * 1024).min(payload.len());
      if pair
        .cli
        .queue_send(stream, Bytes::copy_from_slice(&payload[sent_off..end]))
        .is_err()
      {
        break;
      }
      sent_off = end;
      if sent_off == payload.len() {
        pair.cli.finish_stream(stream)?;
      }
    }
    drive_session_pair(
      &world,
      &mut pair.cli,
      &mut pair.srv,
      &pair.cli_link_li,
      &pair.srv_link_li,
      step,
    );
    while let Some(chunk) = pair.srv.poll_chunk() {
      rx.extend_from_slice(&chunk.data);
      fin |= chunk.fin;
    }
    let una = pair.srv.debug_una(0);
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
    pair.srv.debug_una(0) > SACK_MAX as u32,
    "una never advanced past SACK_MAX: {}",
    pair.srv.debug_una(0)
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
  let (k, r, level) = pair
    .cli
    .debug_fec_parity(0)
    .expect("FEC-enabled sender must own an encoder");
  let recovered = pair.srv.debug_fec_recovered(0);
  eprintln!(
    "[sim] fec {name}: data={data_pkt}pk/{data_byte}B parity={parity_pkt}pk/{parity_byte}B \
     overhead={:.1}% recovered={recovered} (K,R,level)=({k},{r},{level}) stall={max_stall:?}",
    parity_byte as f64 * 100.0 / data_byte as f64
  );
  assert!(recovered > 0, "{name}: parity never repaired a hole");
  assert!(
    level >= min_level,
    "{name}: recovery demand did not raise the parity ladder (level={level})"
  );
  assert!(
    r >= min_r,
    "{name}: adaptive parity stayed at the configured R={r}"
  );
  assert!(
    k <= 14,
    "{name}: adaptive block length widened past the ladder (K={k})"
  );

  // Overhead is bounded: the loss-driven ladder caps parity at 25% of the
  // data lane (round 4 measured 42.7% when a single step jumped to the
  // densest ratio). Retransmissions and headers keep the data lane around
  // 1.2x the payload, so the whole wire must stay under 1.6x.
  assert!(
    parity_byte * 100 <= data_byte * 30,
    "{name}: parity overhead above 30% of data: {parity_byte} vs {data_byte}"
  );
  assert!(
    (data_byte + parity_byte) * 100 <= payload.len() as u64 * wire_pct,
    "{name}: wire overhead above {wire_pct}% of payload: {}",
    data_byte + parity_byte
  );
  OK
}
