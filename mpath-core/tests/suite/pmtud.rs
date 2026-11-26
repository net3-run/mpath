//! Path-MTU discovery: overlay-sized hints, upward climbs and blackhole falls.

use std::time::{Duration, Instant};

use aok::{OK, Void};
use mpath_core::{MTU_BASE, MTU_MAX, MTU_MIN, MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

use super::sim::{Sim, Sink, expect_stream, fill_block, small_cfg};

/// Production-like budget window: a physical LAN base and the 1452 ceiling.
fn lan_cfg() -> MpConfig {
  let mut cfg = small_cfg();
  cfg.mtu_base = MTU_BASE;
  cfg.mtu_max = MTU_MAX;
  cfg
}

fn test_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

#[test]
fn add_path_with_meta_clamps_the_hint() -> Void {
  let now = Instant::now();
  let mut session = MpSession::new(Role::Client, lan_cfg(), vec![41000], now)?;
  let caps = LinkCaps::NONE;

  let overlay = session.add_path_with_meta(0, test_addr(42000), caps, MTU_MIN, now)?;
  assert_eq!(overlay, 0);
  assert_eq!(session.path_mtu(overlay), Some(MTU_MIN));

  let hinted = session.add_path_with_meta(1, test_addr(42001), caps, 0, now)?;
  assert_eq!(session.path_mtu(hinted), Some(MTU_BASE));

  let tiny = session.add_path_with_meta(2, test_addr(42002), caps, 900, now)?;
  assert_eq!(session.path_mtu(tiny), Some(MTU_MIN));

  let huge = session.add_path_with_meta(3, test_addr(42003), caps, 9_000, now)?;
  assert_eq!(session.path_mtu(huge), Some(MTU_BASE));

  let mid = session.add_path_with_meta(4, test_addr(42004), caps, 1_300, now)?;
  assert_eq!(session.path_mtu(mid), Some(1_300));

  let legacy = session.add_path_with_caps(5, test_addr(42005), caps, now)?;
  assert_eq!(session.path_mtu(legacy), Some(MTU_BASE));
  OK
}

/// A 1200-byte overlay hint never blocks the climb: the same path still reaches
/// the 1452 physical ceiling the link actually supports.
#[test]
fn overlay_hint_still_probes_up_to_physical_mtu() -> Void {
  let mut sim = Sim::new_with_hint(lan_cfg(), MTU_MIN);
  sim.set_path_loss([0, 0]);
  assert_eq!(sim.client().path_mtu(0), Some(MTU_MIN));

  let stream = {
    let client = sim.client();
    let id = client.open_stream(StreamClass::Highspeed, true);
    for i in 0..64u32 {
      client.queue_send(id, fill_block(0x3000 + i, 4 * 1024))?;
    }
    id
  };
  let end = sim.run_until(|sim| {
    sim.client().path_mtu(0) == Some(MTU_MAX) && sim.client().path_mtu(1) == Some(MTU_MAX)
  });
  assert_eq!(
    sim.client().path_mtu(0),
    Some(MTU_MAX),
    "overlay-hinted path never probed up to the physical MTU"
  );
  assert!(
    end - sim.t0 < Duration::from_secs(5),
    "MTU climb took too long: {:?}",
    end - sim.t0
  );
  assert_eq!(
    sim.client().stream_class(stream),
    Some(StreamClass::Highspeed)
  );
  OK
}

/// A link that starts blackholing large datagrams (an overlay tunnel shrinking
/// under a previously physical path) sheds to the 1200 floor instead of
/// stalling, keeps delivering on the healthy path, and re-learns the MTU once
/// the cap is lifted.
#[test]
fn blackhole_falls_back_to_floor_and_relearns() -> Void {
  let mut sim = Sim::new_with_hint(lan_cfg(), MTU_MIN);
  sim.set_path_loss([0, 0]);
  let mut sink = Sink::default();
  let block_len = 16 * 1024;
  let blocks = 1024u32;
  let total = u64::from(blocks) * block_len as u64;
  let stream = {
    let client = sim.client();
    let id = client.open_stream(StreamClass::Highspeed, true);
    for i in 0..blocks {
      client.queue_send(id, fill_block(0x4000 + i, block_len))?;
    }
    client.finish_stream(id)?;
    id
  };

  let t_climb = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sim.client().path_mtu(0) == Some(MTU_MAX) && sim.client().path_mtu(1) == Some(MTU_MAX)
  });
  assert_eq!(sim.client().path_mtu(0), Some(MTU_MAX));

  // Path 0 now sits behind a 1280-byte tunnel: every full-size datagram dies.
  sim.set_path_mtu_cap(0, 1_280);
  let t_drop = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sim.client().path_mtu(0) == Some(MTU_MIN)
  });
  assert_eq!(
    sim.client().path_mtu(0),
    Some(MTU_MIN),
    "blackholed path never fell back to the overlay floor"
  );
  assert!(
    t_drop - t_climb < Duration::from_secs(10),
    "blackhole fallback took {:?}",
    t_drop - t_climb
  );

  // The session must keep moving bytes over the healthy path.
  let delivered = sink.byte(stream);
  sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sink.byte(stream) > delivered + 64 * 1024 || sink.fin(stream)
  });
  assert!(
    sink.byte(stream) > delivered + 64 * 1024 || sink.fin(stream),
    "session stalled after the PMTUD fallback at {} bytes",
    sink.byte(stream)
  );

  // The tunnel recovers; the periodic re-check re-learns the physical MTU.
  sim.set_path_mtu_cap(0, 0);
  let t_back = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sim
      .client()
      .path_mtu(0)
      .is_some_and(|mtu| mtu >= MTU_MAX - 32)
  });
  assert!(
    sim
      .client()
      .path_mtu(0)
      .is_some_and(|mtu| mtu >= MTU_MAX - 32),
    "path never re-learned the recovered MTU: {:?}",
    sim.client().path_mtu(0)
  );
  assert!(
    t_back - t_drop < Duration::from_secs(40),
    "MTU re-learning took {:?}",
    t_back - t_drop
  );

  sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sink.fin(stream) && sink.byte(stream) >= total
  });
  assert_eq!(
    sink.data_of.get(&stream).map(Vec::as_slice),
    Some(expect_stream(0x4000, block_len, blocks).as_slice()),
    "delivered bytes diverged from the queued stream"
  );
  OK
}
