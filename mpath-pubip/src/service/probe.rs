use std::{
  cell::{Cell, RefCell},
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  rc::Rc,
  time::Duration,
};

#[cfg(feature = "doh")]
use hio::spawn_local;
#[cfg(all(feature = "dht", feature = "doh"))]
use hio::sync::Notify;
use hio::{join, select, time::timeout};
use log::debug;
use mpath_link::{is_public_ipv4, is_public_ipv6};
use mpath_nat::NatType;

#[cfg(all(feature = "dht", feature = "doh"))]
use super::GROUP_DHT_BASE;
use super::{GROUP_LOCAL_IFACE, ServiceCore, StunSource};
#[cfg(all(feature = "dht", feature = "doh"))]
use crate::AbortOnDrop;
use crate::{
  addr::{IpFamily, scan_local_iface_li},
  racer::{ConsensusTally, ProbeVote, SourceHealth, order_health_li, race_for_quorum},
  stun::{classify_nat, probe_stun_ephemeral},
};

#[derive(Clone, Copy)]
struct LaneV4 {
  ip: Option<Ipv4Addr>,
  confirmed: bool,
  nat: NatType,
  stride: i16,
}

#[derive(Clone, Copy)]
struct LaneV6 {
  ip: Option<Ipv6Addr>,
  confirmed: bool,
  nat: NatType,
}

pub(super) async fn probe_once_core(core: &Rc<ServiceCore>) -> super::PubIpSnapshot {
  if core.stop.is_aborted() {
    return *core.snap.borrow();
  }
  let local = scan_local_iface_li();
  if !local.has_non_loopback_up {
    let offline = super::PubIpSnapshot {
      online: false,
      ..*core.snap.borrow()
    };
    return core.publish(offline);
  }

  // Augment the STUN pool via TXT records once when warm without blocking lane launch.
  #[cfg(feature = "doh")]
  if core.cfg.enable_doh
    && !core.txt_done.get()
    && !core.txt_inflight.get()
    && (core.cfg.stun_v4_li.is_empty() || core.cfg.stun_v6_li.is_empty())
  {
    let core_txt = Rc::clone(core);
    let stop_tok = core.stop.token();
    spawn_local(async move {
      let _ = crate::race_abort(&stop_tok, core_txt.augment_txt_stun()).await;
    })
    .detach();
  }

  let v4_out: Cell<Option<LaneV4>> = Cell::new(None);
  let v6_out: Cell<Option<LaneV6>> = Cell::new(None);

  // Launch IPv4 and IPv6 discovery lanes concurrently so dead IPv6 never stalls IPv4 or vice versa!
  let v4_fut = probe_v4_lane(core, &local.public_v4_li, &v4_out);
  let v6_fut = async {
    let (ip, confirmed, nat) = probe_v6_lane(core, &local.public_v6_li).await;
    v6_out.set(Some(LaneV6 { ip, confirmed, nat }));
  };

  let _ = select(
    core.stop.aborted(),
    timeout(
      core
        .cfg
        .probe_timeout
        .saturating_add(Duration::from_millis(800)),
      join(v4_fut, v6_fut),
    ),
  )
  .await;

  if core.stop.is_aborted() {
    return *core.snap.borrow();
  }

  let l4 = v4_out.get();
  let l6 = v6_out.get();

  let snap = super::PubIpSnapshot {
    v4: l4.and_then(|x| x.ip),
    v6: l6.and_then(|x| x.ip),
    v4_confirmed: l4.is_some_and(|x| x.confirmed),
    v6_confirmed: l6.is_some_and(|x| x.confirmed),
    nat_v4: l4.map_or(NatType::Unknown, |x| x.nat),
    nat_v6: l6.map_or(NatType::Unknown, |x| x.nat),
    stride_v4: l4.map_or(0, |x| x.stride),
    online: true,
    version: 0,
    updated_at: None,
  };
  core.publish(snap)
}

async fn race_family_quorum(
  core: &Rc<ServiceCore>,
  family: IpFamily,
  local_ip_li: &[IpAddr],
) -> (Option<IpAddr>, bool) {
  let tally = RefCell::new(ConsensusTally::new(2, 2));
  for &ip in local_ip_li {
    let _ = tally.borrow_mut().record(ip, GROUP_LOCAL_IFACE, 2);
  }

  let (health_ref, _custom_empty) = match family {
    IpFamily::V4 => (&core.v4_health_li, core.cfg.stun_v4_li.is_empty()),
    IpFamily::V6 => (&core.v6_health_li, core.cfg.stun_v6_li.is_empty()),
  };

  #[cfg(all(feature = "dht", feature = "doh"))]
  let dht_enabled = core.cfg.enable_doh && core.cfg.enable_dht && _custom_empty;
  #[cfg(all(feature = "dht", feature = "doh"))]
  let cold_start = family == IpFamily::V6 && core.cfg.enable_mirror_cold_start;

  #[cfg(all(feature = "dht", feature = "doh"))]
  type DhtVoteSlot = Rc<RefCell<Option<Vec<(IpAddr, u16)>>>>;
  #[cfg(all(feature = "dht", feature = "doh"))]
  let dht_vote_li: DhtVoteSlot = Rc::new(RefCell::new(None));
  #[cfg(all(feature = "dht", feature = "doh"))]
  let dht_done = Rc::new(Notify::new());
  #[cfg(all(feature = "dht", feature = "doh"))]
  let dht_stop = AbortOnDrop::new();

  #[cfg(all(feature = "dht", feature = "doh"))]
  if dht_enabled {
    let core_c = Rc::clone(core);
    let vote_slot_c = Rc::clone(&dht_vote_li);
    let done_c = Rc::clone(&dht_done);
    let dht_tok = dht_stop.token();
    let budget = core.cfg.raced_cfg.total_timeout;
    spawn_local(async move {
      let li = crate::race_abort(
        &dht_tok,
        core_c
          .dht
          .probe_family(family, &core_c.doh, cold_start, budget),
      )
      .await;
      if let Some(li) = li {
        *vote_slot_c.borrow_mut() = Some(li);
      }
      done_c.notify_one();
    })
    .detach();
  }

  let core_snap = Rc::clone(core);
  let attempt_dur = core.cfg.raced_cfg.attempt_timeout;
  let raced = race_for_quorum(
    core.cfg.raced_cfg,
    health_ref,
    core.now_ns(),
    &tally,
    |idx, stop| {
      let src = match family {
        IpFamily::V4 => core_snap.v4_source_li.borrow().get(idx).copied(),
        IpFamily::V6 => core_snap.v6_source_li.borrow().get(idx).copied(),
      };
      async move {
        let src = src?;
        if stop.is_aborted() {
          return None;
        }
        let sample = probe_stun_ephemeral(src.addr, attempt_dur).await.ok()?;
        let ok = match (family, sample.mapped.ip()) {
          (IpFamily::V4, IpAddr::V4(v4)) => is_public_ipv4(v4),
          (IpFamily::V6, IpAddr::V6(v6)) => is_public_ipv6(v6),
          _ => false,
        };
        if !ok {
          return None;
        }
        Some(ProbeVote {
          ip: sample.mapped.ip(),
          group_id: src.group_id,
          weight: 1,
        })
      }
    },
  )
  .await;

  #[cfg(all(feature = "dht", feature = "doh"))]
  if dht_enabled {
    let need_dht = tally.borrow().best().is_none_or(|(_, conf)| !conf);
    if !need_dht {
      dht_stop.abort();
    } else {
      if dht_vote_li.borrow().is_none() {
        let _ = timeout(
          core
            .cfg
            .raced_cfg
            .attempt_timeout
            .min(Duration::from_millis(700)),
          dht_done.notified(),
        )
        .await;
      }
      dht_stop.abort();
      if let Some(li) = dht_vote_li.borrow_mut().take() {
        let mut t = tally.borrow_mut();
        for (idx, (ip, gid)) in li.into_iter().enumerate() {
          let effective_gid = if gid >= GROUP_DHT_BASE {
            gid
          } else {
            GROUP_DHT_BASE.saturating_add(u16::try_from(idx).unwrap_or(0))
          };
          let _ = t.record(ip, effective_gid, 1);
        }
      }
    }
  }

  let final_best = tally.borrow().best().or(raced);
  match final_best {
    Some((addr, conf)) => (Some(addr), conf),
    None => (None, false),
  }
}

fn pick_top_stun_li(
  source_li: &[StunSource],
  health_li: &[SourceHealth],
  now_ns: u64,
  limit: usize,
) -> Vec<SocketAddr> {
  order_health_li(health_li, now_ns, 0)
    .into_iter()
    .filter_map(|idx| source_li.get(idx).map(|s| s.addr))
    .take(limit)
    .collect()
}

async fn probe_v4_lane(
  core: &Rc<ServiceCore>,
  local_public_v4: &[Ipv4Addr],
  out_slot: &Cell<Option<LaneV4>>,
) {
  let local_li: Vec<IpAddr> = local_public_v4.iter().copied().map(IpAddr::V4).collect();
  let (best_ip, confirmed) = race_family_quorum(core, IpFamily::V4, &local_li).await;
  let best_v4 = match best_ip {
    Some(IpAddr::V4(v4)) => Some(v4),
    _ => None,
  };
  let nat = if local_public_v4.iter().any(|&x| Some(x) == best_v4) {
    NatType::OpenInternet
  } else {
    NatType::Unknown
  };
  out_slot.set(Some(LaneV4 {
    ip: best_v4,
    confirmed,
    nat,
    stride: 0,
  }));
  if core.cfg.enable_nat_classify && best_v4.is_some() && nat != NatType::OpenInternet {
    let top_addr_li = pick_top_stun_li(
      &core.v4_source_li.borrow(),
      &core.v4_health_li.borrow(),
      core.now_ns(),
      4,
    );
    if let Ok(nat_res) = classify_nat(&top_addr_li, false, core.cfg.raced_cfg.attempt_timeout).await
    {
      debug!(
        "v4 nat classification: {:?} stride={}",
        nat_res.nat, nat_res.stride
      );
      out_slot.set(Some(LaneV4 {
        ip: best_v4,
        confirmed,
        nat: nat_res.nat,
        stride: nat_res.stride,
      }));
    }
  }
}

async fn probe_v6_lane(
  core: &Rc<ServiceCore>,
  local_public_v6: &[Ipv6Addr],
) -> (Option<Ipv6Addr>, bool, NatType) {
  let local_li: Vec<IpAddr> = local_public_v6.iter().copied().map(IpAddr::V6).collect();
  let (best_ip, confirmed) = race_family_quorum(core, IpFamily::V6, &local_li).await;
  let best_v6 = match best_ip {
    Some(IpAddr::V6(v6)) => Some(v6),
    _ => None,
  };
  let nat = match best_v6 {
    Some(v6) if local_public_v6.contains(&v6) => NatType::OpenInternet,
    Some(_) => NatType::PortRestricted,
    None => NatType::Unknown,
  };
  (best_v6, confirmed, nat)
}
