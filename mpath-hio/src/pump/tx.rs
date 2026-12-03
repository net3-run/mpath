use std::collections::VecDeque;

use mpath_link::{AsyncLink, LinkAddr, LinkCaps};

use super::{
  GSO_BYTE_MAX, GSO_SEG_MAX, GSO_SEG_MIN, TX_MMSG_BATCH, TxProgress, is_emsgsize_err,
  is_fatal_tx_err,
};
use crate::slab::SlabPage;

fn try_flush_gso<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  queue: &mut VecDeque<SlabPage>,
) -> bool {
  let seg_cap = GSO_SEG_MAX.min(usize::from(link.meta().gso_max_seg));
  if !link.gso_enabled() || seg_cap < 2 || queue.len() < 2 {
    return false;
  }
  let seg_len = queue.front().map_or(0, SlabPage::len);
  if !(GSO_SEG_MIN..=usize::from(u16::MAX)).contains(&seg_len) {
    return false;
  }
  let mut run = 1usize;
  let mut total_byte = seg_len;
  for page in queue.iter().skip(1).take(seg_cap - 1) {
    let next_len = page.len();
    if next_len == 0 || total_byte + next_len > GSO_BYTE_MAX || next_len > seg_len {
      break;
    }
    total_byte += next_len;
    run += 1;
    if next_len < seg_len {
      // Only the final segment of a GSO batch may be shorter than `seg_len`.
      break;
    }
  }
  if run < 2 {
    return false;
  }
  let mut seg_arr: [&[u8]; GSO_SEG_MAX] = [&[]; GSO_SEG_MAX];
  for (slot, page) in seg_arr.iter_mut().zip(queue.iter()).take(run) {
    *slot = page.as_slice();
  }
  let Some(Ok(sent_byte)) = link.try_send_prepared_gso(
    &remote,
    &seg_arr[..run],
    u16::try_from(seg_len).unwrap_or(u16::MAX),
  ) else {
    return false;
  };
  // Backends may accept only a prefix of the vector; consume exactly the
  // segments fully or partially written and keep the rest queued.
  let sent_seg = sent_byte
    .saturating_add(seg_len.saturating_sub(1))
    .checked_div(seg_len)
    .unwrap_or(0)
    .min(run);
  for _ in 0..sent_seg {
    let _ = queue.pop_front();
  }
  sent_seg == run
}

fn try_flush_mmsg<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  queue: &mut VecDeque<SlabPage>,
) -> bool {
  let batch_cnt = queue.len().min(TX_MMSG_BATCH);
  if batch_cnt < 2 {
    return false;
  }
  let mut pkt_arr: [&[u8]; TX_MMSG_BATCH] = [&[]; TX_MMSG_BATCH];
  for (slot, page) in pkt_arr.iter_mut().zip(queue.iter()).take(batch_cnt) {
    *slot = page.as_slice();
  }
  match link.try_send_prepared_mmsg(&remote, &pkt_arr[..batch_cnt]) {
    Some(Ok(sent)) if sent > 0 => {
      for _ in 0..sent.min(batch_cnt) {
        let _ = queue.pop_front();
      }
      true
    }
    _ => false,
  }
}

/// Drains whatever `(link, remote)` accepts without awaiting, using prepared
/// GSO batches, `sendmmsg`, and non-blocking `sendto` in that order.
pub(crate) fn flush_queue_sync<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  queue: &mut VecDeque<SlabPage>,
  mut on_emsgsize: impl FnMut(usize),
) -> TxProgress {
  loop {
    if queue.is_empty() {
      return TxProgress::Drained;
    }
    if try_flush_gso(link, remote, queue) || try_flush_mmsg(link, remote, queue) {
      continue;
    }
    let Some(page) = queue.front() else {
      return TxProgress::Drained;
    };
    let pkt_len = page.len();
    let Some(res) = link.try_send_prepared_to(&remote, page.as_slice()) else {
      return TxProgress::Blocked;
    };
    let _ = queue.pop_front();
    if let Err(err) = res {
      if is_emsgsize_err(&err) {
        on_emsgsize(pkt_len.saturating_sub(link.tx_headroom()));
      } else if is_fatal_tx_err(&err, link.meta().caps.contains(LinkCaps::RELIABLE_STREAM)) {
        return TxProgress::Fatal;
      }
    }
  }
}

/// Drains `queue` over `(link, remote)`, sleeping on `send_prepared_to` only
/// when the kernel queue is full. Returns `true` on fatal TX error.
pub(crate) async fn flush_queue_async<L: AsyncLink<SlabPage>>(
  link: &L,
  remote: LinkAddr,
  queue: &mut VecDeque<SlabPage>,
  mut on_emsgsize: impl FnMut(usize),
) -> bool {
  loop {
    match flush_queue_sync(link, remote, queue, &mut on_emsgsize) {
      TxProgress::Drained => return false,
      TxProgress::Fatal => {
        queue.clear();
        return true;
      }
      TxProgress::Blocked => {}
    }
    let Some(page) = queue.pop_front() else {
      return false;
    };
    let pkt_len = page.len();
    let (res, _returned) = link.send_prepared_to(&remote, page).await;
    if let Err(err) = res {
      if is_emsgsize_err(&err) {
        on_emsgsize(pkt_len.saturating_sub(link.tx_headroom()));
      } else if is_fatal_tx_err(&err, link.meta().caps.contains(LinkCaps::RELIABLE_STREAM)) {
        queue.clear();
        return true;
      }
    }
  }
}
