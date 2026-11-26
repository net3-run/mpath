use std::{
  cell::RefCell,
  cmp::Ordering,
  future::{Future, poll_fn},
  net::{IpAddr, Ipv4Addr},
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};

use log::debug;
use qio::{
  spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
};

const HEDGE_MIN_MS: u64 = 75;
const HEDGE_MAX_MS: u64 = 320;
const COOLDOWN_BASE_NS: u64 = 2_000_000_000;
const COOLDOWN_MAX_NS: u64 = 60_000_000_000;
const MAX_VOTE_SLOT: usize = 8;
const MAX_SLOT_GROUP: usize = 8;

/// Tunable parameters for the latency-ranked hedged racer.
#[derive(Clone, Copy, Debug)]
pub struct HedgedCfg {
  pub wave_size: usize,
  pub hedge_delay: Duration,
  pub attempt_timeout: Duration,
  pub total_timeout: Duration,
  pub explore_pct: u8,
}

impl Default for HedgedCfg {
  fn default() -> Self {
    Self {
      wave_size: 3,
      hedge_delay: Duration::from_millis(120),
      attempt_timeout: Duration::from_millis(1200),
      total_timeout: Duration::from_millis(2800),
      explore_pct: 15,
    }
  }
}

/// Adaptive EWMA RTT and cooldown state for one discovery source.
#[derive(Clone, Copy, Debug)]
pub struct SourceHealth {
  pub ewma_rtt_us: u32,
  pub fail_streak: u8,
  pub cooldown_until_ns: u64,
  pub ok_cnt: u32,
  pub group_id: u16,
  pub weight: u8,
  pub prefer_local_tier: bool,
}

impl SourceHealth {
  #[must_use]
  pub const fn new(group_id: u16, weight: u8, prefer_local_tier: bool) -> Self {
    Self {
      ewma_rtt_us: if prefer_local_tier { 50_000 } else { 110_000 },
      fail_streak: 0,
      cooldown_until_ns: 0,
      ok_cnt: 0,
      group_id,
      weight,
      prefer_local_tier,
    }
  }

  pub fn record_ok(&mut self, rtt_us: u32) {
    let clamped = rtt_us.clamp(1_000, 5_000_000);
    if self.ok_cnt == 0 {
      self.ewma_rtt_us = clamped;
    } else {
      self.ewma_rtt_us = ((u64::from(self.ewma_rtt_us) * 3 + u64::from(clamped)) / 4) as u32;
    }
    self.fail_streak = 0;
    self.cooldown_until_ns = 0;
    self.ok_cnt = self.ok_cnt.saturating_add(1);
  }

  pub fn record_fail(&mut self, now_ns: u64) {
    self.fail_streak = self.fail_streak.saturating_add(1).min(8);
    let shift = u32::from(self.fail_streak.saturating_sub(1).min(5));
    self.cooldown_until_ns =
      now_ns.saturating_add((COOLDOWN_BASE_NS << shift).min(COOLDOWN_MAX_NS));
  }

  #[must_use]
  pub fn score(&self) -> u64 {
    let penalty = 1u64 + u64::from(self.fail_streak);
    let tier_bias = if self.prefer_local_tier {
      0u64
    } else {
      20_000u64
    };
    u64::from(self.ewma_rtt_us) * penalty + tier_bias
  }
}

/// Quorum state produced by [`ConsensusTally::record`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuorumStatus {
  Pending,
  Confirmed(IpAddr),
}

#[derive(Clone, Copy, Debug)]
struct VoteSlot {
  occupied: bool,
  ip: IpAddr,
  total_weight: u16,
  group_cnt: u8,
  group_li: [u16; MAX_SLOT_GROUP],
}

impl VoteSlot {
  const fn empty() -> Self {
    Self {
      occupied: false,
      ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
      total_weight: 0,
      group_cnt: 0,
      group_li: [0; MAX_SLOT_GROUP],
    }
  }
}

/// Fixed-size stack-allocated quorum voting table preventing single-provider spoofing.
#[derive(Clone, Debug)]
pub struct ConsensusTally {
  slot_li: [VoteSlot; MAX_VOTE_SLOT],
  min_group_cnt: u8,
  min_weight: u16,
  confirmed: Option<IpAddr>,
}

impl ConsensusTally {
  #[must_use]
  pub const fn new(min_group_cnt: u8, min_weight: u16) -> Self {
    Self {
      slot_li: [VoteSlot::empty(); MAX_VOTE_SLOT],
      min_group_cnt: if min_group_cnt == 0 { 1 } else { min_group_cnt },
      min_weight: if min_weight == 0 { 1 } else { min_weight },
      confirmed: None,
    }
  }

  /// Records one observation from `(group_id, weight)`; returns `Confirmed(ip)`
  /// the instant quorum thresholds are crossed.
  pub fn record(&mut self, ip: IpAddr, group_id: u16, weight: u8) -> QuorumStatus {
    let mut target_idx = None;
    let mut min_idx = 0usize;

    for (i, slot) in self.slot_li.iter().enumerate() {
      if !slot.occupied {
        if target_idx.is_none() {
          target_idx = Some(i);
        }
        continue;
      }
      if slot.ip == ip {
        target_idx = Some(i);
        break;
      }
      if slot.total_weight < self.slot_li[min_idx].total_weight {
        min_idx = i;
      }
    }

    let idx = target_idx.unwrap_or(min_idx);
    let slot = &mut self.slot_li[idx];
    if !slot.occupied || slot.ip != ip {
      *slot = VoteSlot {
        occupied: true,
        ip,
        total_weight: 0,
        group_cnt: 0,
        group_li: [0; MAX_SLOT_GROUP],
      };
    }

    let gcnt = usize::from(slot.group_cnt);
    if !slot.group_li[..gcnt].contains(&group_id) {
      if gcnt < MAX_SLOT_GROUP {
        slot.group_li[gcnt] = group_id;
        slot.group_cnt += 1;
      }
      slot.total_weight = slot.total_weight.saturating_add(u16::from(weight.max(1)));
    }

    if slot.group_cnt >= self.min_group_cnt && slot.total_weight >= self.min_weight {
      if self.confirmed.is_none() {
        self.confirmed = Some(ip);
      }
      return QuorumStatus::Confirmed(ip);
    }

    QuorumStatus::Pending
  }

  /// Returns `(confirmed_ip, confirmed)` if confirmed, or the highest-weight tentative IP.
  #[must_use]
  pub fn best(&self) -> Option<(IpAddr, bool)> {
    if let Some(ip) = self.confirmed {
      return Some((ip, true));
    }
    let best_slot = self
      .slot_li
      .iter()
      .filter(|s| s.occupied)
      .max_by_key(|s| (s.group_cnt, s.total_weight))?;
    Some((best_slot.ip, false))
  }
}

/// Outcome produced by a single probe task passed into [`race_for_quorum`].
#[derive(Clone, Copy, Debug)]
pub struct ProbeVote {
  pub ip: IpAddr,
  pub group_id: u16,
  pub weight: u8,
}

/// Selects probe order combining EWMA latency ranking, group stratification for wave 0,
/// and epsilon-greedy exploration so failed sources recover when routes heal.
pub fn order_health_li(health_li: &[SourceHealth], now_ns: u64, explore_pct: u8) -> Vec<usize> {
  let mut ready_li: Vec<usize> = (0..health_li.len())
    .filter(|&i| health_li[i].cooldown_until_ns <= now_ns)
    .collect();
  let mut cooled_li: Vec<usize> = (0..health_li.len())
    .filter(|&i| health_li[i].cooldown_until_ns > now_ns)
    .collect();

  let cmp =
    |&a: &usize, &b: &usize| -> Ordering { health_li[a].score().cmp(&health_li[b].score()) };
  ready_li.sort_by(cmp);
  cooled_li.sort_by(cmp);

  if ready_li.len() >= 3 {
    let g0 = health_li[ready_li[0]].group_id;
    let mut placed = 1usize;
    for slot in 1..3 {
      if let Some(pos) = ready_li.iter().skip(placed).position(|&idx| {
        let gid = health_li[idx].group_id;
        gid != g0 && (slot == 1 || gid != health_li[ready_li[1]].group_id)
      }) {
        ready_li.swap(placed, placed + pos);
        placed += 1;
      }
    }
  }

  if ready_li.len() > 3 && fastrand::u8(0..100) < explore_pct {
    let pick = fastrand::usize(3..ready_li.len());
    ready_li.swap(2, pick);
  }

  ready_li.extend(cooled_li);
  ready_li
}

/// Races asynchronous source probes in hedged waves until `tally` confirms a public IP,
/// or until all candidates complete / `cfg.total_timeout` expires.
pub async fn race_for_quorum<F, Fut>(
  cfg: HedgedCfg,
  health_li: &RefCell<Vec<SourceHealth>>,
  now_ns: u64,
  tally: &RefCell<ConsensusTally>,
  mut make_probe: F,
) -> Option<(IpAddr, bool)>
where
  F: FnMut(usize, Rc<AbortSource>) -> Fut,
  Fut: Future<Output = Option<ProbeVote>> + 'static,
{
  let order_li = {
    let h = health_li.borrow();
    if h.is_empty() {
      return tally.borrow().best();
    }
    if let Some((ip, true)) = tally.borrow().best() {
      return Some((ip, true));
    }
    order_health_li(&h, now_ns, cfg.explore_pct)
  };
  if order_li.is_empty() {
    return tally.borrow().best();
  }

  let hedge_delay = {
    let h = health_li.borrow();
    let mut rtt_li: Vec<u32> = h
      .iter()
      .filter(|x| x.ok_cnt > 0)
      .map(|x| x.ewma_rtt_us)
      .collect();
    if rtt_li.is_empty() {
      cfg.hedge_delay
    } else {
      rtt_li.sort_unstable();
      let p75 = rtt_li[(rtt_li.len() * 3 / 4).min(rtt_li.len() - 1)];
      let ms = ((u64::from(p75) * 3 / 2) / 1000).clamp(HEDGE_MIN_MS, HEDGE_MAX_MS);
      Duration::from_millis(ms)
    }
  };

  type RacedSlotLi = Vec<(usize, Option<(u32, ProbeVote)>)>;
  let in_flight = Rc::new(RefCell::new(0usize));
  let result_li: Rc<RefCell<RacedSlotLi>> =
    Rc::new(RefCell::new(Vec::with_capacity(order_li.len())));
  let notify = Rc::new(Notify::new());
  let stop = Rc::new(AbortSource::new());
  let deadline = Instant::now() + cfg.total_timeout;
  let wave_size = cfg.wave_size.max(1);
  let mut cursor = 0usize;

  loop {
    let wave_end = (cursor + wave_size).min(order_li.len());
    for &idx in &order_li[cursor..wave_end] {
      let fut = make_probe(idx, Rc::clone(&stop));
      let fl = Rc::clone(&in_flight);
      let out = Rc::clone(&result_li);
      let wake = Rc::clone(&notify);
      let task_stop = Rc::clone(&stop);
      let attempt_budget = cfg.attempt_timeout;

      *in_flight.borrow_mut() += 1;
      spawn_local(async move {
        let t0 = Instant::now();
        let res = {
          let mut pfut = pin!(timeout(attempt_budget, fut));
          let mut pstop = pin!(task_stop.aborted());
          poll_fn(|cx| {
            if pstop.as_mut().poll(cx).is_ready() {
              return Poll::Ready(None);
            }
            match pfut.as_mut().poll(cx) {
              Poll::Ready(Ok(Some(v))) => Poll::Ready(Some(v)),
              Poll::Ready(_) => Poll::Ready(None),
              Poll::Pending => Poll::Pending,
            }
          })
          .await
        };
        let rtt_us = (t0.elapsed().as_micros() as u32).max(1);
        if let Some(vote) = res {
          out.borrow_mut().push((idx, Some((rtt_us, vote))));
        } else if !task_stop.is_aborted() {
          out.borrow_mut().push((idx, None));
        }
        let mut guard = fl.borrow_mut();
        *guard = guard.saturating_sub(1);
        wake.notify_waiter_li();
      })
      .detach();
    }
    cursor = wave_end;

    let hedge_deadline = Instant::now() + hedge_delay;
    let mut loop_done = false;
    loop {
      let drained: Vec<(usize, Option<(u32, ProbeVote)>)> =
        result_li.borrow_mut().drain(..).collect();
      if !drained.is_empty() {
        let mut h = health_li.borrow_mut();
        let mut t = tally.borrow_mut();
        for (idx, item) in drained {
          match item {
            Some((rtt_us, vote)) => {
              if let Some(slot) = h.get_mut(idx) {
                slot.record_ok(rtt_us);
              }
              if let QuorumStatus::Confirmed(ip) = t.record(vote.ip, vote.group_id, vote.weight) {
                debug!("quorum confirmed public ip={ip} in {}us", rtt_us);
                stop.abort();
                loop_done = true;
              }
            }
            None => {
              if let Some(slot) = h.get_mut(idx) {
                slot.record_fail(now_ns);
              }
            }
          }
        }
      }

      if loop_done {
        break;
      }

      let active = *in_flight.borrow();
      let now = Instant::now();
      if now >= deadline || (cursor >= order_li.len() && active == 0) {
        stop.abort();
        loop_done = true;
        break;
      }
      if cursor < order_li.len() && (now >= hedge_deadline || active == 0) {
        break;
      }
      let next_tick = if cursor < order_li.len() {
        deadline.min(hedge_deadline)
      } else {
        deadline
      };
      let _ = timeout(next_tick.saturating_duration_since(now), notify.notified()).await;
    }

    if loop_done {
      break;
    }
  }

  tally.borrow().best()
}
