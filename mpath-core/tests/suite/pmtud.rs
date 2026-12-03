//! Path-MTU discovery: overlay-sized hints, upward climbs and blackhole falls.

use std::time::{Duration, Instant};

use aok::{OK, Void};
use bytes::Bytes;
use mpath_core::{
  MTU_BASE, MTU_MAX, MTU_MAX_V4, MTU_MAX_V6, MTU_MIN, MpConfig, MpSession, Role, StreamClass,
  wire::{HEADER_LEN, PacketKind},
};
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

use super::sim::{Sim, Sink, expect_stream, fill_block, small_cfg};

/// Production-like budget window: custom 1340 base and default ceiling.
fn lan_cfg() -> MpConfig {
  let mut cfg = small_cfg();
  cfg.mtu_base = 1_340;
  cfg.mtu_max = MTU_MAX;
  cfg
}

fn test_v6_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV6);
  addr.ip[15] = 1;
  addr.port_hint = port;
  addr
}

/// Completes a 1-RTT `Hello`/`HelloAck` handshake between `cli` and `srv` over raw datagrams.
fn pump_pair(cli: &mut MpSession, srv: &mut MpSession, now: Instant) {
  let mut q_to_srv: Vec<(usize, Vec<u8>)> = Vec::new();
  let mut q_to_cli: Vec<(usize, Vec<u8>)> = Vec::new();
  cli.poll_transmit(now, &mut |path_id, buf| {
    q_to_srv.push((path_id, buf.to_vec()));
    buf.len()
  });
  for (path_id, pkt) in q_to_srv {
    let _ = srv.on_datagram(path_id, &pkt, now);
  }
  srv.poll_transmit(now, &mut |path_id, buf| {
    q_to_cli.push((path_id, buf.to_vec()));
    buf.len()
  });
  for (path_id, pkt) in q_to_cli {
    let _ = cli.on_datagram(path_id, &pkt, now);
  }
}

#[test]
fn add_path_with_meta_clamps_the_hint() -> Void {
  assert_eq!(MTU_BASE, 1_340);
  let now = Instant::now();
  let mut session = MpSession::new(Role::Client, lan_cfg(), vec![41000], now)?;
  let caps = LinkCaps::NONE;

  let overlay = session.add_path_with_meta(0, LinkAddr::loopback_v4(42000), caps, MTU_MIN, now)?;
  assert_eq!(overlay, 0);
  assert_eq!(session.path_mtu(overlay), Some(MTU_MIN));

  let hinted = session.add_path_with_meta(1, LinkAddr::loopback_v4(42001), caps, 0, now)?;
  assert_eq!(session.path_mtu(hinted), Some(MTU_BASE));

  let tiny = session.add_path_with_meta(2, LinkAddr::loopback_v4(42002), caps, 900, now)?;
  assert_eq!(session.path_mtu(tiny), Some(MTU_MIN));

  let huge = session.add_path_with_meta(3, LinkAddr::loopback_v4(42003), caps, 9_000, now)?;
  assert_eq!(session.path_mtu(huge), Some(MTU_BASE));

  let mid = session.add_path_with_meta(4, LinkAddr::loopback_v4(42004), caps, 1_300, now)?;
  assert_eq!(session.path_mtu(mid), Some(1_300));

  let legacy = session.add_path_with_caps(5, LinkAddr::loopback_v4(42005), caps, now)?;
  assert_eq!(session.path_mtu(legacy), Some(MTU_BASE));

  let tcp = session.add_path_with_meta(
    6,
    LinkAddr::loopback_v4(42006),
    LinkCaps::RELIABLE_STREAM,
    1_460,
    now,
  )?;
  assert_eq!(session.path_mtu(tcp), Some(1_460));

  let v6_udp = session.add_path_with_meta(7, test_v6_addr(42007), LinkCaps::IPV6, 0, now)?;
  assert_eq!(session.path_mtu(v6_udp), Some(MTU_MIN));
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

/// Heterogeneous path MTUs (1200 overlay on path 0 + 1452 WAN on path 1) never
/// clamp the 1452 path down to 1200, and oversized 1452-byte packets split
/// cleanly when repaired onto the 1200 path.
#[test]
fn heterogeneous_mtu_avoids_min_active_cap_and_splits_rtx() -> Void {
  let t0 = Instant::now();
  let mut cfg = lan_cfg();
  cfg.mtu_base = MTU_MAX;
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000, 41001], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000, 42001], t0)?;
  cli.add_path_with_meta(0, LinkAddr::loopback_v4(42000), LinkCaps::NONE, MTU_MIN, t0)?;
  cli.add_path_with_meta(1, LinkAddr::loopback_v4(42001), LinkCaps::NONE, MTU_MAX, t0)?;
  srv.add_path_with_meta(0, LinkAddr::loopback_v4(41000), LinkCaps::NONE, MTU_MIN, t0)?;
  srv.add_path_with_meta(1, LinkAddr::loopback_v4(41001), LinkCaps::NONE, MTU_MAX, t0)?;

  let owd = Duration::from_millis(10);
  // In-flight packet: (deliver_at, to_server, src_path, payload).
  type WirePkt = (Instant, bool, usize, Vec<u8>);
  let mut wire: Vec<WirePkt> = Vec::new();
  let mut max_p1_len = 0usize;
  let mut sink = Sink::default();
  let expected = expect_stream(0x5100, 16 * 1024, 16);
  let mut stream_id: Option<u32> = None;
  let mut dropped_p1_large = false;

  for step in 0..800u64 {
    let now = t0 + Duration::from_millis(step * 2);
    let mut keep = Vec::new();
    for ev in wire {
      if ev.0 <= now {
        if ev.1 {
          let _ = srv.on_datagram(ev.2, &ev.3, now);
        } else {
          let _ = cli.on_datagram(ev.2, &ev.3, now);
        }
      } else {
        keep.push(ev);
      }
    }
    wire = keep;
    while let Some(c) = srv.poll_chunk() {
      sink.push(c);
    }
    while cli.poll_chunk().is_some() {}

    if stream_id.is_none() && cli.is_active() && srv.is_active() && cli.stats().active_path_cnt == 2
    {
      let id = cli.open_stream(StreamClass::Highspeed, true);
      cli.queue_send(id, Bytes::copy_from_slice(&expected))?;
      cli.finish_stream(id)?;
      stream_id = Some(id);
    }
    cli.poll_transmit(now, &mut |path_id, buf| {
      if path_id == 1 && buf.get(1).copied() == Some(3) {
        max_p1_len = max_p1_len.max(buf.len());
        // Drop one large >1200B path-1 packet once and kill path 1 so it must
        // split onto the 1200-MTU path 0.
        if !dropped_p1_large && buf.len() > MTU_MIN as usize {
          dropped_p1_large = true;
          return buf.len();
        }
      }
      if path_id == 0 && buf.len() > MTU_MIN as usize {
        return buf.len();
      }
      wire.push((now + owd, true, path_id, buf.to_vec()));
      buf.len()
    });
    if dropped_p1_large && max_p1_len > 1280 {
      cli.on_path_lost(1, now);
    }
    srv.poll_transmit(now, &mut |path_id, buf| {
      wire.push((now + owd, false, path_id, buf.to_vec()));
      buf.len()
    });
    if let Some(id) = stream_id
      && sink.fin(id)
    {
      break;
    }
  }
  let id = stream_id.expect("stream never started");
  assert!(
    max_p1_len > 1280,
    "path 1 stayed clamped near 1200: max_p1_len={max_p1_len}"
  );
  assert!(sink.fin(id), "stream stalled after split failover");
  assert_eq!(
    sink.data_of.get(&id).map(Vec::as_slice),
    Some(expected.as_slice())
  );
  OK
}

#[test]
fn ipv4_and_ipv6_respect_family_mtu_ceiling() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig::default();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000, 41001], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000, 42001], t0)?;
  cli.add_path_with_meta(0, LinkAddr::loopback_v4(42000), LinkCaps::NONE, MTU_MIN, t0)?;
  cli.add_path_with_meta(1, test_v6_addr(42001), LinkCaps::IPV6, MTU_MIN, t0)?;
  srv.add_path_with_meta(0, LinkAddr::loopback_v4(41000), LinkCaps::NONE, MTU_MIN, t0)?;
  srv.add_path_with_meta(1, test_v6_addr(41001), LinkCaps::IPV6, MTU_MIN, t0)?;

  for step in 0..8u64 {
    pump_pair(&mut cli, &mut srv, t0 + Duration::from_millis(step * 10));
  }
  assert!(cli.is_active() && srv.is_active());
  assert_eq!(cli.path_mtu(0), Some(MTU_MAX_V4));
  assert_eq!(cli.path_mtu(1), Some(MTU_MAX_V6));
  OK
}

#[test]
fn emsgsize_narrows_probe_in_zero_rtt() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig::default();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000], t0)?;
  cli.add_path_with_meta(0, LinkAddr::loopback_v4(42000), LinkCaps::NONE, MTU_MIN, t0)?;
  srv.add_path_with_meta(0, LinkAddr::loopback_v4(41000), LinkCaps::NONE, MTU_MIN, t0)?;
  pump_pair(&mut cli, &mut srv, t0);
  assert!(cli.is_active());

  let mut sent_probe_li = Vec::new();
  cli.poll_transmit(t0 + Duration::from_millis(10), &mut |_id, buf| {
    if buf.get(1).copied() == Some(PacketKind::PathProbe.to_u8()) {
      sent_probe_li.push(buf.len());
    }
    buf.len()
  });
  assert_eq!(sent_probe_li.len(), 1);
  assert_eq!(sent_probe_li[0], usize::from(MTU_MAX_V4));

  // Local EMSGSIZE collapses `hi` and schedules an immediate smaller plateau probe (0 RTT).
  cli.on_path_emsgsize(0, sent_probe_li[0], t0 + Duration::from_millis(11));
  let mut next_probe = None;
  cli.poll_transmit(t0 + Duration::from_millis(11), &mut |_id, buf| {
    if buf.get(1).copied() == Some(PacketKind::PathProbe.to_u8()) {
      next_probe = Some(buf.len());
    }
    buf.len()
  });
  assert_eq!(next_probe, Some(1_452));
  OK
}

#[test]
fn may_fragment_suppresses_upward_probing() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig::default();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000], t0)?;
  cli.add_path_with_meta(
    0,
    LinkAddr::loopback_v4(42000),
    LinkCaps::MAY_FRAGMENT,
    MTU_MIN,
    t0,
  )?;
  srv.add_path_with_meta(0, LinkAddr::loopback_v4(41000), LinkCaps::NONE, MTU_MIN, t0)?;

  let mut probe_seen = false;
  for step in 0..20u64 {
    let now = t0 + Duration::from_millis(step * 100);
    let mut to_srv = Vec::new();
    cli.poll_transmit(now, &mut |id, buf| {
      if buf.get(1).copied() == Some(PacketKind::PathProbe.to_u8()) && buf.len() > HEADER_LEN + 32 {
        probe_seen = true;
      }
      to_srv.push((id, buf.to_vec()));
      buf.len()
    });
    for (id, pkt) in to_srv {
      let _ = srv.on_datagram(id, &pkt, now);
    }
    let mut to_cli = Vec::new();
    srv.poll_transmit(now, &mut |id, buf| {
      to_cli.push((id, buf.to_vec()));
      buf.len()
    });
    for (id, pkt) in to_cli {
      let _ = cli.on_datagram(id, &pkt, now);
    }
  }
  assert!(cli.is_active());
  assert!(!probe_seen, "MAY_FRAGMENT path must not emit padded probes");
  assert_eq!(cli.path_mtu(0), Some(MTU_MIN));
  OK
}

#[test]
fn wide_initial_cwnd_blackhole_uses_small_probe() -> Void {
  let mut cfg = small_cfg();
  cfg.mtu_base = MTU_MIN;
  cfg.mtu_max = MTU_MAX_V4;
  // 32 MSS fills the test's whole small queue in one flight, so no small data
  // packet follows the first large loss.
  cfg.cc.initial_cwnd = 32 * 1_200;
  let mut sim = Sim::new_with_hint(cfg, MTU_MIN);
  sim.set_path_loss([0, 0]);

  let mut cliff_at: Option<Instant> = None;
  let mut queued = 0usize;
  let mut hi_sid = 0u32;
  let mut ctrl_sid = 0u32;
  let mut step_idx = 0u64;
  let t_drop = sim.run_until(|s| {
    let now = s.t0 + Duration::from_millis(step_idx * 2);
    step_idx += 1;
    if cliff_at.is_none() && s.client().path_mtu(0) == Some(MTU_MAX_V4) {
      cliff_at = Some(now);
      s.set_path_mtu_cap(0, 1_280);
      s.client().on_path_lost(1, now);
      hi_sid = s.client().open_stream(StreamClass::Highspeed, true);
      ctrl_sid = s.client().open_stream(StreamClass::Smooth, true);
    }
    if cliff_at.is_some() && queued < 8 {
      queued += 1;
      s.client()
        .queue_send(hi_sid, fill_block(0x7100 + queued as u32, 4 * 1024))
        .expect("queue large");
      s.client()
        .queue_send(ctrl_sid, fill_block(0x8100 + queued as u32, 256))
        .expect("queue small");
    }
    cliff_at.is_some() && s.client().path_mtu(0) == Some(MTU_MIN)
  });
  let t_start = cliff_at.expect("path never climbed to 1472");
  assert!(
    t_drop - t_start < Duration::from_secs(1),
    "wide-window blackhole took {:?}",
    t_drop - t_start
  );
  OK
}

#[test]
fn mixed_traffic_blackhole_triggers_fast_while_general_loss_does_not() -> Void {
  let mut cfg = small_cfg();
  cfg.mtu_base = MTU_MIN;
  cfg.mtu_max = MTU_MAX_V4;
  let mut sim = Sim::new_with_hint(cfg.clone(), MTU_MIN);
  sim.set_path_loss([0, 0]);

  // Keep a single monotonic clock across climb -> 1280 cliff -> mixed-traffic fallback.
  let mut cliff_at: Option<Instant> = None;
  let mut queued = 0usize;
  let mut hi_sid = 0u32;
  let mut ctrl_sid = 0u32;
  let mut step_idx = 0u64;
  let t_drop = sim.run_until(|s| {
    let now = s.t0 + Duration::from_millis(step_idx * 2);
    step_idx += 1;
    if cliff_at.is_none() && s.client().path_mtu(0) == Some(MTU_MAX_V4) {
      cliff_at = Some(now);
      s.set_path_mtu_cap(0, 1_280);
      s.client().on_path_lost(1, now);
      hi_sid = s.client().open_stream(StreamClass::Highspeed, true);
      ctrl_sid = s.client().open_stream(StreamClass::Smooth, true);
    }
    if cliff_at.is_some() && queued < 8 {
      queued += 1;
      s.client()
        .queue_send(hi_sid, fill_block(0x7000 + queued as u32, 4 * 1024))
        .expect("queue large");
      s.client()
        .queue_send(ctrl_sid, fill_block(0x8000 + queued as u32, 256))
        .expect("queue small");
    }
    cliff_at.is_some() && s.client().path_mtu(0) == Some(MTU_MIN)
  });
  let t_start = cliff_at.expect("path never climbed to 1472");
  assert!(
    t_drop - t_start < Duration::from_secs(2),
    "mixed-traffic blackhole took {:?}",
    t_drop - t_start
  );

  // Sub-case B: on a healthy 1472 path experiencing general loss of BOTH small and
  // large packets, PMTUD does not falsely collapse MTU when some traffic completes.
  let mut sim2 = Sim::new_with_hint(cfg, MTU_MIN);
  sim2.set_path_loss([0, 0]);
  let mut climbed = false;
  let mut s2 = 0u32;
  let mut sm2 = 0u32;
  let mut sink2 = Sink::default();
  sim2.run_until(|s| {
    if !climbed && s.client().path_mtu(0) == Some(MTU_MAX_V4) {
      climbed = true;
      s.set_path_loss([15, 0]);
      s2 = s.client().open_stream(StreamClass::Highspeed, true);
      sm2 = s.client().open_stream(StreamClass::Smooth, true);
      for i in 0..16u32 {
        s.client()
          .queue_send(s2, fill_block(0x9000 + i, 2 * 1024))
          .expect("queue large");
        s.client()
          .queue_send(sm2, fill_block(0xA000 + i, 200))
          .expect("queue small");
      }
      s.client().finish_stream(s2).expect("fin large");
      s.client().finish_stream(sm2).expect("fin small");
    }
    s.drain_server(&mut sink2);
    climbed && sink2.fin(s2) && sink2.fin(sm2)
  });
  assert!(climbed, "path 0 never climbed to 1472");
  assert!(
    sim2.client().path_mtu(0).is_some_and(|mtu| mtu > MTU_MIN),
    "general random loss must not collapse MTU to floor: {:?}",
    sim2.client().path_mtu(0)
  );
  OK
}

#[test]
fn plateau_and_min_step_converge_without_one_byte_tail() -> Void {
  let mut cfg = small_cfg();
  cfg.mtu_base = MTU_MIN;
  cfg.mtu_max = MTU_MAX_V4;
  let mut sim = Sim::new_with_hint(cfg, MTU_MIN);
  sim.set_path_loss([0, 0]);
  sim.set_path_mtu_cap(0, 1_392);
  let t0 = sim.t0;
  let sid = sim.client().open_stream(StreamClass::Highspeed, true);
  sim
    .client()
    .queue_send(sid, fill_block(0xB000, 32 * 1024))?;
  let t_done = sim.run_until(|s| s.client().path_mtu(0).is_some_and(|m| m >= 1_380));
  let mtu = sim.client().path_mtu(0).unwrap_or(0);
  assert!(
    (1_376..=1_392).contains(&mtu),
    "converged MTU {mtu} outside expected [1376, 1392] window"
  );
  assert!(
    t_done - t0 < Duration::from_secs(5),
    "plateau convergence took {:?}",
    t_done - t0
  );
  OK
}
