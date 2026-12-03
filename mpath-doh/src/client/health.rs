use std::{cmp::Ordering, time::Duration};

use mpath_nat::{EwmaRtt, adaptive_hedge_delay};

use super::DohCore;

const HEDGE_MIN_MS: u64 = 90;
const HEDGE_MAX_MS: u64 = 350;
const INIT_EWMA_RTT_US_CN: u32 = 80_000;
const INIT_EWMA_RTT_US_GLOBAL: u32 = 120_000;

#[derive(Clone, Copy, Debug)]
pub(super) struct ProviderHealth {
  pub(super) rtt: EwmaRtt,
}

impl ProviderHealth {
  pub(super) const fn new(is_cn: bool) -> Self {
    Self {
      rtt: EwmaRtt::new(if is_cn {
        INIT_EWMA_RTT_US_CN
      } else {
        INIT_EWMA_RTT_US_GLOBAL
      }),
    }
  }

  pub(super) fn score(&self, prefer_cn: bool, is_cn: bool) -> u64 {
    let penalty = 1u64 + u64::from(self.rtt.fail_streak);
    let cn_bonus = if prefer_cn && is_cn { 0u64 } else { 15_000u64 };
    u64::from(self.rtt.ewma_rtt_us) * penalty + cn_bonus
  }
}

impl DohCore {
  /// Ranks providers by EWMA score, keeping wave 0 diverse across region and group.
  pub(super) fn rank_provider_li(&self, now_ns: u64) -> Vec<usize> {
    let health_li = self.health_li.borrow();
    let prefer_cn = self.cfg.prefer_cn;
    let mut ready_li = Vec::with_capacity(health_li.len());
    let mut cooled_li = Vec::new();
    for (i, h) in health_li.iter().enumerate() {
      if self.cfg.provider_li[i].ip_li.is_empty() {
        continue;
      }
      if h.rtt.in_cooldown(now_ns) {
        cooled_li.push(i);
      } else {
        ready_li.push(i);
      }
    }

    let cmp_score = |&a: &usize, &b: &usize| -> Ordering {
      let sa = health_li[a].score(prefer_cn, self.cfg.provider_li[a].is_cn);
      let sb = health_li[b].score(prefer_cn, self.cfg.provider_li[b].is_cn);
      sa.cmp(&sb)
    };
    ready_li.sort_by(cmp_score);
    cooled_li.sort_by(cmp_score);

    if ready_li.len() >= 2 {
      let first_cn = self.cfg.provider_li[ready_li[0]].is_cn;
      let first_grp = self.cfg.provider_li[ready_li[0]].group_id;
      if let Some(pos) = ready_li.iter().skip(1).position(|&i| {
        let p = &self.cfg.provider_li[i];
        p.is_cn != first_cn || p.group_id != first_grp
      }) {
        let idx = pos + 1;
        if idx > 1 {
          ready_li.swap(1, idx);
        }
      }
    }

    ready_li.extend(cooled_li);
    ready_li
  }

  pub(super) fn adaptive_hedge_delay(&self) -> Duration {
    let mut rtt_li: Vec<u32> = self
      .health_li
      .borrow()
      .iter()
      .filter(|h| h.rtt.ok_cnt > 0)
      .map(|h| h.rtt.ewma_rtt_us)
      .collect();
    adaptive_hedge_delay(
      &mut rtt_li,
      self.cfg.hedge_delay,
      HEDGE_MIN_MS,
      HEDGE_MAX_MS,
    )
  }
}
