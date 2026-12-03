use std::{net::Ipv4Addr, time::Duration};

use mpath_ctl::PeerEndpoint;
use mpath_link::AsyncLink;
use mpath_nat::NatType;
use mpath_punch::{Candidate, PunchContext, PunchCoordinator, PunchProfile, SymPuncher};
use mpath_sim::{LinkProfile, SimControlPair, SimNat, SimWorld, run_pair};

const TRIAL_CNT: usize = 24;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn try_punch(nat_a: SimNat, nat_b: SimNat, strat: &SymPuncher, seed: u64) -> Option<bool> {
  let type_a = nat_a.nat;
  let stride_a = nat_a.stride;
  let type_b = nat_b.nat;
  let stride_b = nat_b.stride;
  let world = SimWorld::new(seed);
  let prof = LinkProfile {
    prop_delay: Duration::from_millis(15),
    ..Default::default()
  };
  let n_a = world.add_node_with_nat(nat_a, prof, false);
  let n_b = world.add_node_with_nat(nat_b, prof, false);
  let host_a = world.host(n_a);
  let host_b = world.host(n_b);
  let (sig_a, sig_b) = SimControlPair::new(
    &world,
    PeerEndpoint::relay(b"node-a"),
    PeerEndpoint::relay(b"node-b"),
    Duration::from_millis(10),
  );

  let probe_a = world.bind_socket(n_a, false, 0).ok()?;
  let probe_b = world.bind_socket(n_b, false, 0).ok()?;
  let ext_a = world.stun_reflect(&probe_a);
  let ext_b = world.stun_reflect(&probe_b);
  let local_a = probe_a.meta().local;
  let local_b = probe_b.meta().local;

  let prof_a = PunchProfile::new(
    type_a,
    stride_a,
    999,
    vec![
      Candidate {
        addr: ext_a,
        priority: 100,
        reflexive: true,
      },
      Candidate {
        addr: local_a,
        priority: 50,
        reflexive: false,
      },
    ],
  );
  let prof_b = PunchProfile::new(
    type_b,
    stride_b,
    500,
    vec![
      Candidate {
        addr: ext_b,
        priority: 100,
        reflexive: true,
      },
      Candidate {
        addr: local_b,
        priority: 50,
        reflexive: false,
      },
    ],
  );

  let (neg_a, neg_b) = run_pair(
    &world,
    PunchCoordinator::negotiate(&sig_a, &prof_a, 1),
    PunchCoordinator::negotiate(&sig_b, &prof_b, 2),
    Duration::from_secs(2),
  )
  .ok()?;
  let (seen_b, _, role_a) = neg_a.ok()?;
  let (seen_a, _, role_b) = neg_b.ok()?;

  let coord_a = PunchCoordinator::new();
  let coord_b = PunchCoordinator::new();
  let ctx_a = PunchContext::new(
    &host_a,
    &sig_a,
    0xDEAD_C0DE,
    &prof_a,
    &seen_b,
    Duration::from_secs(4),
  );
  let ctx_b = PunchContext::new(
    &host_b,
    &sig_b,
    0xDEAD_C0DE,
    &prof_b,
    &seen_a,
    Duration::from_secs(4),
  );
  let (res_a, res_b) = run_pair(
    &world,
    coord_a.run_strategy(1, role_a, &ctx_a, strat),
    coord_b.run_strategy(2, role_b, &ctx_b, strat),
    Duration::from_secs(5),
  )
  .ok()?;
  Some(!res_a.ok()?.is_empty() && !res_b.ok()?.is_empty())
}

fn rate(
  nat_a: impl Fn(usize) -> SimNat,
  nat_b: impl Fn(usize) -> SimNat,
  strat: &SymPuncher,
) -> usize {
  let mut ok = 0usize;
  for i in 0..TRIAL_CNT {
    if try_punch(nat_a(i), nat_b(i), strat, 0x5100 + i as u64).unwrap_or(false) {
      ok += 1;
    }
  }
  ok * 100 / TRIAL_CNT
}

#[test]
fn sym_to_cone_multi_round_success_rate_exceeds_92pct() {
  let pct = rate(
    |i| {
      SimNat::new(NatType::SymmetricEasyInc, Ipv4Addr::new(198, 51, 100, 41))
        .with_port_range(21000 + (i as u16) * 211, 21300 + (i as u16) * 211)
    },
    |i| {
      SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 42))
        .with_port_range(22000 + (i as u16) * 173, 22300 + (i as u16) * 173)
    },
    &SymPuncher::sym_to_cone(),
  );
  println!("SymToCone multi-round success rate: {pct}%");
  assert!(pct > 92, "SymToCone success rate only {pct}%");
}

#[test]
fn both_easy_sym_stride_three_success_rate_exceeds_95pct() {
  let pct = rate(
    |i| {
      let mut nat = SimNat::new(NatType::SymmetricEasyInc, Ipv4Addr::new(198, 51, 100, 51))
        .with_port_range(30000 + (i as u16) * 251, 30300 + (i as u16) * 251);
      nat.stride = 3;
      nat
    },
    |i| {
      let mut nat = SimNat::new(NatType::SymmetricEasyInc, Ipv4Addr::new(198, 51, 100, 52))
        .with_port_range(31000 + (i as u16) * 239, 31300 + (i as u16) * 239);
      nat.stride = 3;
      nat
    },
    &SymPuncher::both_easy_sym(),
  );
  println!("BothEasySym(stride=3) success rate: {pct}%");
  assert!(pct > 95, "BothEasySym(stride=3) success rate only {pct}%");
}
