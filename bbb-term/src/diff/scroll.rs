use std::rc::Rc;

use ihash::{HashMap, HashMapExt};

use super::{STACK_SCROLL_ROW_CNT, ScrollHint};
use crate::{
  cell::{Cell, Row},
  grid::RowBuf,
  style::StyleTable,
};

#[inline]
pub(super) fn cell_equal_with(
  a: Cell,
  a_tab: &StyleTable,
  b: Cell,
  b_tab: &StyleTable,
  same_tab: bool,
) -> bool {
  if same_tab {
    a == b
  } else {
    a.ch == b.ch && a.attr == b.attr && a_tab.get(a.style_id) == b_tab.get(b.style_id)
  }
}

#[inline]
pub(super) fn row_equal_rc(a: &Rc<Row>, b: &Rc<Row>) -> bool {
  Rc::ptr_eq(a, b)
    || (a.occ == b.occ
      && a.wrapped == b.wrapped
      && a.cell_li.len() == b.cell_li.len()
      && a.fingerprint() == b.fingerprint()
      && **a == **b)
}

pub(super) fn row_equal_with(
  a: &Rc<Row>,
  a_tab: &StyleTable,
  b: &Rc<Row>,
  b_tab: &StyleTable,
  same_tab: bool,
) -> bool {
  if same_tab {
    return row_equal_rc(a, b);
  }
  if a.occ != b.occ
    || a.wrapped != b.wrapped
    || a.cell_li.len() != b.cell_li.len()
    || a.extra != b.extra
  {
    return false;
  }
  a.cell_li[..usize::from(a.occ)]
    .iter()
    .zip(&b.cell_li[..usize::from(b.occ)])
    .all(|(&ca, &cb)| cell_equal_with(ca, a_tab, cb, b_tab, false))
}

#[inline]
pub(super) fn scrolled_prev_row(
  prev: &RowBuf,
  r_idx: usize,
  hint: ScrollHint,
) -> (Option<&Rc<Row>>, bool) {
  let top = usize::from(hint.top);
  let bottom = usize::from(hint.bottom);
  if r_idx < top || r_idx > bottom {
    return (prev.get_rc(r_idx), false);
  }
  if hint.delta > 0 {
    let shift = usize::from(hint.delta.unsigned_abs());
    if r_idx + shift <= bottom {
      (prev.get_rc(r_idx + shift), false)
    } else {
      (None, true)
    }
  } else {
    let shift = usize::from(hint.delta.unsigned_abs());
    if r_idx >= top + shift {
      (prev.get_rc(r_idx - shift), false)
    } else {
      (None, true)
    }
  }
}

/// O(R) fingerprint histogram scroll detector supporting full-screen up/down and
/// `DECSTBM` partial scroll regions while skipping blank-row hash collisions.
#[must_use]
pub(crate) fn detect_scroll(prev: &RowBuf, next: &RowBuf) -> Option<ScrollHint> {
  let n = prev.len();
  if n != next.len() || n < 3 {
    return None;
  }

  let mut prev_fp_map: HashMap<u64, u16> = HashMap::with_capacity(n);
  for r in 0..n {
    let row = prev.row(r);
    if row.is_blank_row() {
      continue;
    }
    prev_fp_map
      .entry(row.fingerprint())
      .and_modify(|slot| *slot = u16::MAX)
      .or_insert(r as u16);
  }
  if prev_fp_map.is_empty() {
    return None;
  }

  let max_delta = n - 1;
  let vote_len = max_delta * 2 + 1;
  let mut stack_vote_li = [0u16; STACK_SCROLL_ROW_CNT * 2];
  let mut heap_vote_li;
  let vote_li: &mut [u16] = if vote_len <= stack_vote_li.len() {
    &mut stack_vote_li[..vote_len]
  } else {
    heap_vote_li = vec![0u16; vote_len];
    &mut heap_vote_li
  };

  for r in 0..n {
    let row = next.row(r);
    if row.is_blank_row() {
      continue;
    }
    if let Some(&prev_r) = prev_fp_map.get(&row.fingerprint())
      && prev_r != u16::MAX
    {
      let delta = i32::from(prev_r) - r as i32;
      if delta != 0 {
        let idx = (delta + max_delta as i32) as usize;
        vote_li[idx] = vote_li[idx].saturating_add(1);
      }
    }
  }

  let mut best_vote_cnt = 0u16;
  let mut best_delta = 0i32;
  for (idx, &cnt) in vote_li.iter().enumerate() {
    if cnt == 0 {
      continue;
    }
    let delta = idx as i32 - max_delta as i32;
    if delta == 0 {
      continue;
    }
    if cnt > best_vote_cnt || (cnt == best_vote_cnt && delta.abs() < best_delta.abs()) {
      best_vote_cnt = cnt;
      best_delta = delta;
    }
  }
  if best_vote_cnt == 0 || best_delta == 0 {
    return None;
  }

  let shift = usize::try_from(best_delta.unsigned_abs()).ok()?;
  if shift >= n {
    return None;
  }

  let mut first_match: Option<usize> = None;
  let mut last_match = 0usize;
  let mut match_cnt = 0usize;
  if best_delta > 0 {
    for r in 0..(n - shift) {
      let next_rc = next.row_rc(r);
      if !next_rc.is_blank_row() && row_equal_rc(prev.row_rc(r + shift), next_rc) {
        if first_match.is_none() {
          first_match = Some(r);
        }
        last_match = r;
        match_cnt += 1;
      }
    }
  } else {
    for r in shift..n {
      let next_rc = next.row_rc(r);
      if !next_rc.is_blank_row() && row_equal_rc(prev.row_rc(r - shift), next_rc) {
        if first_match.is_none() {
          first_match = Some(r);
        }
        last_match = r;
        match_cnt += 1;
      }
    }
  }
  let first = first_match?;
  if match_cnt == 0 {
    return None;
  }

  let (raw_top, raw_bottom) = if best_delta > 0 {
    (first, (last_match + shift).min(n - 1))
  } else {
    (first - shift, last_match)
  };

  let fixed_top_end = (0..raw_top)
    .rfind(|&r| !next.row(r).is_blank_row() && row_equal_rc(prev.row_rc(r), next.row_rc(r)))
    .map_or(0, |r| r + 1);
  let fixed_bot_start = ((raw_bottom + 1)..n)
    .find(|&r| !next.row(r).is_blank_row() && row_equal_rc(prev.row_rc(r), next.row_rc(r)))
    .unwrap_or(n);

  let top = fixed_top_end;
  let bottom = fixed_bot_start - 1;
  if top >= bottom || shift > bottom - top {
    return None;
  }

  let Ok(delta) = i16::try_from(best_delta) else {
    return None;
  };
  let hint = ScrollHint {
    top: top as u16,
    bottom: bottom as u16,
    delta,
  };
  let mut no_scroll_dirty = 0usize;
  let mut with_scroll_dirty = 0usize;
  for r in top..=bottom {
    let next_rc = next.row_rc(r);
    if !row_equal_rc(prev.row_rc(r), next_rc) {
      no_scroll_dirty += 1;
    }
    let unchanged_after = match scrolled_prev_row(prev, r, hint) {
      (Some(pr), _) => row_equal_rc(pr, next_rc),
      (None, _) => next_rc.is_blank_row(),
    };
    if !unchanged_after {
      with_scroll_dirty += 1;
    }
  }

  if with_scroll_dirty + 1 < no_scroll_dirty {
    Some(hint)
  } else {
    None
  }
}
