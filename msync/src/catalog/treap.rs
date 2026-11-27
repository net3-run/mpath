use std::cmp::Ordering;

use ihash::hash64;

use crate::model::{ReconciliationIndex, Summary};

#[inline]
pub(super) fn combine_sum(a: &Summary, b: &Summary) -> Summary {
  Summary {
    count: a.count.wrapping_add(b.count),
    size: a.size.wrapping_add(b.size),
    fingerprint: a.fingerprint.xor(b.fingerprint),
  }
}

#[inline]
pub(super) fn diff_sum(hi: &Summary, lo: &Summary) -> Summary {
  Summary {
    count: hi.count.wrapping_sub(lo.count),
    size: hi.size.wrapping_sub(lo.size),
    fingerprint: hi.fingerprint.xor(lo.fingerprint),
  }
}

fn key_prio(key: &ReconciliationIndex) -> u64 {
  let mut buf = [0u8; 40];
  buf[..8].copy_from_slice(&key.timestamp.as_u64().to_le_bytes());
  buf[8..40].copy_from_slice(key.subspace.as_bytes());
  hash64(&buf) ^ hash64(key.path.as_rel().as_bytes())
}

#[derive(Clone, Debug)]
struct Node {
  key: ReconciliationIndex,
  prio: u64,
  self_sum: Summary,
  sub_sum: Summary,
  left: Option<Box<Node>>,
  right: Option<Box<Node>>,
}

impl Node {
  fn new(key: ReconciliationIndex, prio: u64, self_sum: Summary) -> Box<Self> {
    Box::new(Self {
      key,
      prio,
      sub_sum: self_sum.clone(),
      self_sum,
      left: None,
      right: None,
    })
  }

  #[inline]
  fn recompute(&mut self) {
    let mut sum = self.self_sum.clone();
    if let Some(ref left) = self.left {
      sum = combine_sum(&left.sub_sum, &sum);
    }
    if let Some(ref right) = self.right {
      sum = combine_sum(&sum, &right.sub_sum);
    }
    self.sub_sum = sum;
  }
}

fn rotate_right(mut y: Box<Node>) -> Box<Node> {
  let Some(mut x) = y.left.take() else {
    return y;
  };
  y.left = x.right.take();
  y.recompute();
  x.right = Some(y);
  x.recompute();
  x
}

fn rotate_left(mut x: Box<Node>) -> Box<Node> {
  let Some(mut y) = x.right.take() else {
    return x;
  };
  x.right = y.left.take();
  x.recompute();
  y.left = Some(x);
  y.recompute();
  y
}

fn insert_node(
  node_opt: Option<Box<Node>>,
  key: ReconciliationIndex,
  prio: u64,
  sum: Summary,
) -> Box<Node> {
  let Some(mut node) = node_opt else {
    return Node::new(key, prio, sum);
  };
  match key.cmp(&node.key) {
    Ordering::Less => {
      let left = insert_node(node.left.take(), key, prio, sum);
      let rotate = left.prio > node.prio;
      node.left = Some(left);
      node.recompute();
      if rotate { rotate_right(node) } else { node }
    }
    Ordering::Greater => {
      let right = insert_node(node.right.take(), key, prio, sum);
      let rotate = right.prio > node.prio;
      node.right = Some(right);
      node.recompute();
      if rotate { rotate_left(node) } else { node }
    }
    Ordering::Equal => {
      node.self_sum = sum;
      node.recompute();
      node
    }
  }
}

fn remove_node(node_opt: Option<Box<Node>>, key: &ReconciliationIndex) -> Option<Box<Node>> {
  let mut node = node_opt?;
  match key.cmp(&node.key) {
    Ordering::Less => {
      node.left = remove_node(node.left.take(), key);
      node.recompute();
      Some(node)
    }
    Ordering::Greater => {
      node.right = remove_node(node.right.take(), key);
      node.recompute();
      Some(node)
    }
    Ordering::Equal => match (node.left.is_some(), node.right.is_some()) {
      (false, false) => None,
      (true, false) => node.left.take(),
      (false, true) => node.right.take(),
      (true, true) => {
        let go_right = node
          .left
          .as_ref()
          .zip(node.right.as_ref())
          .is_some_and(|(l, r)| l.prio > r.prio);
        if go_right {
          let mut rotated = rotate_right(node);
          rotated.right = remove_node(rotated.right.take(), key);
          rotated.recompute();
          Some(rotated)
        } else {
          let mut rotated = rotate_left(node);
          rotated.left = remove_node(rotated.left.take(), key);
          rotated.recompute();
          Some(rotated)
        }
      }
    },
  }
}

/// Deterministic order-statistic treap indexed by [`ReconciliationIndex`] storing
/// commutative [`Summary`] aggregates on every subtree for `O(log N)` RBSR queries.
#[derive(Clone, Debug, Default)]
pub(super) struct OrderTreap {
  root: Option<Box<Node>>,
}

impl OrderTreap {
  pub(super) fn new() -> Self {
    Self { root: None }
  }

  pub(super) fn insert(&mut self, key: ReconciliationIndex, sum: Summary) {
    let prio = key_prio(&key);
    let root = self.root.take();
    self.root = Some(insert_node(root, key, prio, sum));
  }

  pub(super) fn remove(&mut self, key: &ReconciliationIndex) {
    let root = self.root.take();
    self.root = remove_node(root, key);
  }

  #[inline]
  pub(super) fn total_summary(&self) -> Summary {
    self
      .root
      .as_deref()
      .map_or_else(Summary::neutral, |n| n.sub_sum.clone())
  }

  /// Aggregates every entry strictly less than `bound` in `O(log N)` time and `O(1)` space.
  pub(super) fn summary_less_than(&self, bound: &ReconciliationIndex) -> Summary {
    let mut cur = self.root.as_deref();
    let mut acc = Summary::neutral();
    while let Some(node) = cur {
      if &node.key < bound {
        if let Some(left) = node.left.as_deref() {
          acc = combine_sum(&acc, &left.sub_sum);
        }
        acc = combine_sum(&acc, &node.self_sum);
        cur = node.right.as_deref();
      } else {
        cur = node.left.as_deref();
      }
    }
    acc
  }

  /// Exact half-open `[start, end)` summary in `O(log N)` via subtree prefix sums.
  pub(super) fn range_summary(
    &self,
    start: &ReconciliationIndex,
    end: Option<&ReconciliationIndex>,
  ) -> Summary {
    if let Some(end_key) = end {
      if start >= end_key {
        return Summary::neutral();
      }
      let hi = self.summary_less_than(end_key);
      let lo = self.summary_less_than(start);
      diff_sum(&hi, &lo)
    } else {
      let hi = self.total_summary();
      let lo = self.summary_less_than(start);
      diff_sum(&hi, &lo)
    }
  }

  /// Returns the zero-based `rank`-th key in reconciliation order in `O(log N)` time.
  pub(super) fn kth_key(&self, mut rank: u64) -> Option<&ReconciliationIndex> {
    let mut cur = self.root.as_deref();
    while let Some(node) = cur {
      let left_cnt = node.left.as_deref().map_or(0, |l| l.sub_sum.count);
      if rank < left_cnt {
        cur = node.left.as_deref();
      } else if rank == left_cnt {
        return Some(&node.key);
      } else {
        rank -= left_cnt + 1;
        cur = node.right.as_deref();
      }
    }
    None
  }

  pub(super) fn iter_range<'a>(
    &'a self,
    start: &'a ReconciliationIndex,
    end: Option<&'a ReconciliationIndex>,
  ) -> RangeIter<'a> {
    let mut iter = RangeIter {
      stack: Vec::new(),
      end,
    };
    if end.is_some_and(|e| start >= e) {
      return iter;
    }
    let mut cur = self.root.as_deref();
    while let Some(node) = cur {
      if &node.key < start {
        cur = node.right.as_deref();
      } else {
        if end.is_none_or(|e| &node.key < e) {
          iter.stack.push(node);
        }
        cur = node.left.as_deref();
      }
    }
    iter
  }
}

pub(super) struct RangeIter<'a> {
  stack: Vec<&'a Node>,
  end: Option<&'a ReconciliationIndex>,
}

impl<'a> Iterator for RangeIter<'a> {
  type Item = &'a ReconciliationIndex;

  fn next(&mut self) -> Option<Self::Item> {
    let node = self.stack.pop()?;
    if self.end.is_some_and(|e| &node.key >= e) {
      self.stack.clear();
      return None;
    }
    let mut cur = node.right.as_deref();
    while let Some(child) = cur {
      if self.end.is_none_or(|e| &child.key < e) {
        self.stack.push(child);
      }
      cur = child.left.as_deref();
    }
    Some(&node.key)
  }
}
