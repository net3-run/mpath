//! Shared-dumbbell multi-flow fairness: two independent `MpSession` pairs send
//! through one common bottleneck queue at the sender node. The Jain fairness
//! index is measured over a steady-state window once both flows are backlogged,
//! and the harness also fails if either flow ever stops progressing (a stranded
//! wire-seq hole would otherwise hide inside the aggregate JFI).

use std::{net::Ipv4Addr, slice, time::Duration};

use aok::{OK, Void, anyhow};
use bytes::Bytes;
use ctor::ctor;
use log_init::init as init_log;
use mpath_cc::CongestionMode;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimFlow, SimLink, SimWorld, drive_flow_li};

#[ctor(unsafe)]
fn _log_init() {
  init_log();
}

const FLOW_CNT: usize = 2;
/// A flow with an unacked hole may wait out RACK/PTO, but it must never freeze.
const STALL_MAX: Duration = Duration::from_secs(2);

/// Jain fairness index, per-flow rates, and the longest observed stall.
type DumbbellResult = (f64, Vec<f64>, Duration);

/// One case: label, propagation delay, bandwidth, and queue budget.
type FairnessCase = (&'static str, Duration, u64, usize);

struct FlowSess {
  cli: MpSession,
  srv: MpSession,
  cli_link: SimLink,
  srv_link: SimLink,
  sent_off: usize,
  rx_byte: u64,
  last_una: u32,
  last_una_at: Duration,
  max_stall: Duration,
}

/// One dumbbell case: both clients live on `n_a`, whose shared shaper is the
/// bottleneck; each server sits on its own clean node.
struct DumbbellCfg {
  seed: u64,
  prop: Duration,
  bw_bps: u64,
  queue_byte: usize,
  mode_li: [CongestionMode; FLOW_CNT],
}

fn jain(rate_li: &[f64]) -> f64 {
  let sum: f64 = rate_li.iter().sum();
  let sq: f64 = rate_li.iter().map(|r| r * r).sum();
  if sq == 0.0 {
    0.0
  } else {
    sum * sum / (rate_li.len() as f64 * sq)
  }
}

fn run_dumbbell(p: &DumbbellCfg) -> aok::Result<DumbbellResult> {
  let world = SimWorld::new(p.seed);
  let bottleneck = LinkProfile {
    prop_delay: p.prop,
    bw_bps: p.bw_bps,
    queue_byte_cap: p.queue_byte,
    ..Default::default()
  };
  let clean = LinkProfile {
    prop_delay: p.prop,
    ..Default::default()
  };
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 31),
    bottleneck,
  );

  let cfg = MpConfig::default();
  let t0 = world.now();
  let payload = vec![0x6b_u8; 12 * 1024 * 1024];
  let mut flow_li = Vec::with_capacity(FLOW_CNT);
  for i in 0..FLOW_CNT {
    let off = i as u16;
    let n_b = world.add_node(
      NatType::OpenInternet,
      Ipv4Addr::new(198, 51, 100, 41 + off as u8),
      clean,
    );
    let cli_link = world.bind_socket(n_a, false, 62000 + off)?;
    let srv_link = world.bind_socket(n_b, false, 63000 + off)?;
    let srv_addr = world.node_pub_addr(n_b, LinkKind::UdpV4, 63000 + off);
    let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![62000 + off], t0)?;
    let srv = MpSession::new(Role::Server, cfg.clone(), vec![63000 + off], t0)?;
    cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, t0)?;
    flow_li.push(FlowSess {
      cli,
      srv,
      cli_link,
      srv_link,
      sent_off: 0,
      rx_byte: 0,
      last_una: 0,
      last_una_at: Duration::ZERO,
      max_stall: Duration::ZERO,
    });
  }

  let step = Duration::from_millis(2);
  let max_sim = Duration::from_secs(120);
  let pump = |flow_li: &mut [FlowSess]| {
    let mut sim_flow_li: Vec<SimFlow<'_>> = flow_li
      .iter_mut()
      .map(|f| SimFlow {
        cli: &mut f.cli,
        srv: &mut f.srv,
        cli_link_li: slice::from_ref(&f.cli_link),
        srv_link_li: slice::from_ref(&f.srv_link),
      })
      .collect();
    drive_flow_li(&world, &mut sim_flow_li, step);
  };

  while flow_li
    .iter()
    .any(|f| !f.cli.is_active() || !f.srv.is_active())
  {
    if world.elapsed() > max_sim {
      return Err(anyhow!("handshake stalled at {:?}", world.elapsed()));
    }
    pump(&mut flow_li);
  }

  let mut stream_li = Vec::with_capacity(FLOW_CNT);
  for (i, flow) in flow_li.iter_mut().enumerate() {
    flow.cli.set_congestion_mode(p.mode_li[i], world.now());
    stream_li.push(flow.cli.open_stream(StreamClass::Highspeed, true));
  }

  const WARMUP: Duration = Duration::from_secs(5);
  const END: Duration = Duration::from_secs(16);
  const STALL_SINCE: Duration = Duration::from_millis(1_500);
  let mut start_byte_li: Option<Vec<u64>> = None;
  while world.elapsed() < END {
    if world.elapsed() > max_sim {
      return Err(anyhow!("transfer stalled at {:?}", world.elapsed()));
    }
    for (i, flow) in flow_li.iter_mut().enumerate() {
      while flow.sent_off < payload.len() {
        let end = (flow.sent_off + 32 * 1024).min(payload.len());
        if flow
          .cli
          .queue_send(
            stream_li[i],
            Bytes::copy_from_slice(&payload[flow.sent_off..end]),
          )
          .is_err()
        {
          break;
        }
        flow.sent_off = end;
      }
    }
    pump(&mut flow_li);
    let now = world.elapsed();
    for flow in flow_li.iter_mut() {
      while let Some(chunk) = flow.srv.poll_chunk() {
        flow.rx_byte += chunk.data.len() as u64;
      }
      let una = flow.srv.debug_una(0);
      if una != flow.last_una {
        flow.last_una = una;
        flow.last_una_at = now;
      } else if now > STALL_SINCE {
        flow.max_stall = flow.max_stall.max(now.saturating_sub(flow.last_una_at));
      }
    }
    if start_byte_li.is_none() && now >= WARMUP {
      start_byte_li = Some(flow_li.iter().map(|f| f.rx_byte).collect());
    }
  }

  let start_byte_li = start_byte_li.ok_or_else(|| anyhow!("warmup window never opened"))?;
  let win = (END - WARMUP).as_secs_f64();
  let rate_li: Vec<f64> = flow_li
    .iter()
    .zip(start_byte_li)
    .map(|(f, start)| (f.rx_byte.saturating_sub(start) as f64) / win)
    .collect();
  let max_stall = flow_li
    .iter()
    .map(|f| f.max_stall)
    .max()
    .unwrap_or_default();
  if rate_li.iter().any(|&r| r <= 0.0) {
    return Err(anyhow!("flow starved: rates={rate_li:?}"));
  }
  Ok((jain(&rate_li), rate_li, max_stall))
}

fn assert_case(name: &str, p: DumbbellCfg, min_jfi: f64) -> aok::Result<()> {
  let (jfi, rate_li, max_stall) = run_dumbbell(&p)?;
  eprintln!("[sim] {name}: jfi={jfi:.4} rates={rate_li:?} max_stall={max_stall:?}");
  assert!(
    max_stall <= STALL_MAX,
    "{name} stranded a flow for {max_stall:?} (rates={rate_li:?})"
  );
  assert!(
    jfi >= min_jfi,
    "{name} shared-bottleneck Jain index {jfi:.4} < {min_jfi:.2} (rates={rate_li:?})"
  );
  OK
}

fn case_li() -> [FairnessCase; 3] {
  [
    (
      "20ms/400k/32k",
      Duration::from_millis(10),
      400_000,
      32 * 1024,
    ),
    (
      "60ms/400k/64k",
      Duration::from_millis(30),
      400_000,
      64 * 1024,
    ),
    (
      "120ms/600k/128k",
      Duration::from_millis(60),
      600_000,
      128 * 1024,
    ),
  ]
}

#[test]
fn bbrv3_vs_bbrv3_shared_dumbbell_is_fair() -> Void {
  for (i, (name, prop, bw, queue)) in case_li().into_iter().enumerate() {
    assert_case(
      &format!("bbrv3-bbrv3 {name}"),
      DumbbellCfg {
        seed: 0x0020_2801 + i as u64,
        prop,
        bw_bps: bw,
        queue_byte: queue,
        mode_li: [CongestionMode::Highspeed; FLOW_CNT],
      },
      0.90,
    )?;
  }
  OK
}

#[test]
fn bbrv3_vs_cubic_shared_dumbbell_is_fair() -> Void {
  for (i, (name, prop, bw, queue)) in case_li().into_iter().enumerate() {
    assert_case(
      &format!("bbrv3-cubic {name}"),
      DumbbellCfg {
        seed: 0x0020_2811 + i as u64,
        prop,
        bw_bps: bw,
        queue_byte: queue,
        mode_li: [CongestionMode::Highspeed, CongestionMode::Balanced],
      },
      // The 20 ms shallow-buffer pairing is the tightest case; both sides must
      // land within a few percent of an equal split.
      if i == 0 { 0.95 } else { 0.90 },
    )?;
  }
  OK
}

/// Regression: a dropped `SkipSeq` (or a retransmission losing the EDT release
/// instant to fresh data) used to freeze one flow's cumulative `una` for many
/// seconds. Both flows must keep advancing under a lossy shared queue.
#[test]
fn shared_dumbbell_never_strands_a_flow() -> Void {
  assert_case(
    "no-stall bbrv3-bbrv3 20ms/400k/32k",
    DumbbellCfg {
      seed: 0x0020_2801,
      prop: Duration::from_millis(10),
      bw_bps: 400_000,
      queue_byte: 32 * 1024,
      mode_li: [CongestionMode::Highspeed; FLOW_CNT],
    },
    0.90,
  )
}
