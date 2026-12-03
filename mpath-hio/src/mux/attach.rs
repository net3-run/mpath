use std::{pin::pin, rc::Rc, time::Instant};

use bytes::{Buf, BytesMut};
use hio::{Either, select, sync::AbortSource, time::timeout};
use mpath_link::{AsyncLink, RxMeta};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

use super::{
  MUX_ATTACH_CTR_MAX, MUX_ATTACH_FRAME_LEN, MUX_TCP_ATTACH_ACK, MUX_TCP_ATTACH_MAGIC,
  MUX_TCP_ATTACH_TIMEOUT,
  entry::{MuxEntry, MuxTarget, take_tx_ctr},
  inner::MuxInner,
};
use crate::{
  pump::{DgramRxHandler, run_dgram_rx_loop},
  slab::SlabPage,
  tcp::TcpLink,
  udp::HioUdpLink,
};

pub(super) async fn handle_mux_tcp_conn(inner: Rc<MuxInner>, link: TcpLink) {
  let mut stop_fut = pin!(inner.stop.aborted());
  let Some(page) = inner.pool.take_for(256) else {
    return;
  };
  let Either::Right(Ok((res, mut page))) = select(
    stop_fut.as_mut(),
    timeout(MUX_TCP_ATTACH_TIMEOUT, link.recv_from(page)),
  )
  .await
  else {
    return;
  };
  let Ok((n, _)) = res else {
    return;
  };
  page.truncate(n);
  let Some(sid) = ObfsKey::peek_session_id(page.as_slice()) else {
    return;
  };
  let attach_opt = {
    let mut map = inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      return;
    };
    let Some((from_client, attach_ctr)) = entry.key.extract_nonce_ctr(page.as_slice()) else {
      return;
    };
    let seen = !from_client || entry.attach_ctr_li.contains(&attach_ctr);
    let ok = !seen
      && entry
        .key
        .open_in_place(page.as_mut_slice())
        .is_ok_and(|plain| {
          plain.len() == MUX_ATTACH_FRAME_LEN
            && plain[..4] == MUX_TCP_ATTACH_MAGIC
            && plain[4..12] == sid.to_le_bytes()
        });
    if ok {
      match take_tx_ctr(&mut entry.tx_ctr) {
        Some(ctr) => {
          if entry.attach_ctr_li.len() == MUX_ATTACH_CTR_MAX {
            entry.attach_ctr_li.pop_front();
          }
          entry.attach_ctr_li.push_back(attach_ctr);
          Some((entry.key, ctr))
        }
        None => None,
      }
    } else {
      None
    }
  };
  drop(page);
  let Some((key, ctr)) = attach_opt else {
    return;
  };

  let Some(mut ack_page) = inner.pool.take_for(64) else {
    return;
  };
  let mut payload = [0u8; MUX_ATTACH_FRAME_LEN];
  payload[..4].copy_from_slice(&MUX_TCP_ATTACH_ACK);
  payload[4..12].copy_from_slice(&sid.to_le_bytes());
  ack_page.prepare_len(OBFS_HDR_LEN + MUX_ATTACH_FRAME_LEN);
  let Ok(sealed_len) = key.seal_into(false, ctr, &payload, ack_page.as_mut_slice()) else {
    return;
  };
  ack_page.truncate(sealed_len);
  if !try_reserve_tcp_slot(&inner, sid) {
    return;
  }
  let mut slot_guard = TcpSlotGuard {
    inner: &inner,
    sid,
    armed: true,
  };
  let remote = link.remote_addr();
  let Either::Right(Ok((send_res, _returned))) = select(
    stop_fut.as_mut(),
    timeout(MUX_TCP_ATTACH_TIMEOUT, link.send_to(remote, ack_page)),
  )
  .await
  else {
    return;
  };
  if send_res.is_err() {
    return;
  }
  let link_rc = Rc::new(link);
  let attached_opt = {
    let mut map = inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      return;
    };
    // Consume the reservation in the same borrow as the attach so a UDP roam
    // cannot take the slot between the capacity check and the path insert.
    let pid_opt = entry.attach_tcp_path_reserved(Rc::clone(&link_rc), Instant::now());
    slot_guard.disarm();
    pid_opt.map(|pid| {
      MuxInner::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
      (pid, Rc::clone(&entry.session_stop))
    })
  };
  let Some((path_id, sess_stop)) = attached_opt else {
    return;
  };
  drop(slot_guard);
  inner.wake();
  spawn_mux_tcp_rx(Rc::clone(&inner), sess_stop, sid, path_id, link_rc).await;
}

/// Reserves one TCP attach slot, returning `false` when the session is gone or
/// already at `path_max`.
fn try_reserve_tcp_slot(inner: &MuxInner, sid: u64) -> bool {
  let mut map = inner.entry_map.borrow_mut();
  let Some(entry) = map.get_mut(&sid) else {
    return false;
  };
  if entry.io.session.path_li_len() + entry.tcp_reserved >= entry.io.session.path_max() {
    return false;
  }
  entry.tcp_reserved += 1;
  true
}

/// Releases a TCP attach reservation on drop.
struct TcpSlotGuard<'a> {
  inner: &'a MuxInner,
  sid: u64,
  armed: bool,
}

impl TcpSlotGuard<'_> {
  /// Marks the reservation as consumed by the attach.
  fn disarm(&mut self) {
    self.armed = false;
  }
}

impl Drop for TcpSlotGuard<'_> {
  fn drop(&mut self) {
    if self.armed
      && let Some(entry) = self.inner.entry_map.borrow_mut().get_mut(&self.sid)
    {
      entry.tcp_reserved = entry.tcp_reserved.saturating_sub(1);
    }
  }
}

pub(super) async fn spawn_mux_tcp_rx(
  inner: Rc<MuxInner>,
  sess_stop: Rc<AbortSource>,
  sid: u64,
  path_id: usize,
  link_rc: Rc<TcpLink>,
) {
  let mut stop_fut = pin!(inner.stop.aborted());
  let mut sess_stop_fut = pin!(sess_stop.aborted());
  loop {
    let rx_fut = link_rc.recv_frame_bytes_mut();
    let res = match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), rx_fut)).await {
      Either::Left(()) | Either::Right(Either::Left(())) => break,
      Either::Right(Either::Right(res)) => res,
    };
    let Ok(mut frame) = res else {
      if let Some(e) = inner.entry_map.borrow_mut().get_mut(&sid) {
        e.io.session.on_path_lost(path_id, Instant::now());
        e.tx.retire_path(path_id);
        MuxInner::enqueue_dirty_locked(sid, e, &inner.dirty_q);
      }
      inner.wake();
      break;
    };
    {
      let mut map = inner.entry_map.borrow_mut();
      let Some(entry) = map.get_mut(&sid) else {
        break;
      };
      let total = frame.len();
      if let Ok(plain) = entry
        .key
        .open_in_place_table(&mut frame, true, &mut entry.rx_replay)
      {
        let plain_len = plain.len();
        let plain_start = total.saturating_sub(plain_len);
        frame.advance(plain_start);
        frame.truncate(plain_len);
        entry
          .io
          .deliver_plain_bytes(path_id, frame.freeze(), 0, Instant::now());
        MuxInner::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
      }
    }
    inner.wake();
  }
}

pub(super) struct SessionUdpCtx {
  pub inner: Rc<MuxInner>,
  pub sess_stop: Rc<AbortSource>,
  pub path_stop: Rc<AbortSource>,
  pub sid: u64,
  pub map_idx: usize,
  pub default_path_id: usize,
  pub link_rc: Rc<HioUdpLink>,
}

fn resolve_session_udp_path(
  entry: &MuxEntry,
  ctx: &SessionUdpCtx,
  src: mpath_link::LinkAddr,
) -> Option<usize> {
  if let Some(pid) = entry.udp_path_map.get(&(ctx.map_idx, src)).copied() {
    return Some(pid);
  }
  if entry
    .bind_li
    .get(ctx.default_path_id)
    .is_some_and(|(t, _)| matches!(t, MuxTarget::Udp { link } if Rc::ptr_eq(link, &ctx.link_rc)))
  {
    Some(ctx.default_path_id)
  } else {
    None
  }
}

fn deliver_session_udp_pkt(
  ctx: &SessionUdpCtx,
  meta: RxMeta,
  mut page: SlabPage,
  now: Instant,
) -> bool {
  if ctx.path_stop.is_aborted() {
    return false;
  }
  let mut map = ctx.inner.entry_map.borrow_mut();
  let Some(entry) = map.get_mut(&ctx.sid) else {
    return false;
  };
  let Some(pid) = resolve_session_udp_path(entry, ctx, meta.src) else {
    return false;
  };
  let mut arena = ctx.inner.rx_arena.borrow_mut();
  let slice = page.as_mut_slice();
  let seg_len = usize::from(meta.gso_seg);
  if seg_len > 0 && slice.len() > seg_len {
    for seg in slice.chunks_mut(seg_len) {
      if let Ok(plain) = entry
        .key
        .open_in_place_table(seg, true, &mut entry.rx_replay)
      {
        entry
          .io
          .deliver_plain(pid, plain, meta.ecn, &mut arena, now);
      }
    }
  } else if let Ok(plain) = entry
    .key
    .open_in_place_table(slice, true, &mut entry.rx_replay)
  {
    entry
      .io
      .deliver_plain(pid, plain, meta.ecn, &mut arena, now);
  }
  MuxInner::enqueue_dirty_locked(ctx.sid, entry, &ctx.inner.dirty_q);
  true
}

struct SessionUdpHandler<'a> {
  ctx: &'a SessionUdpCtx,
  woke: bool,
  dead: bool,
}

impl DgramRxHandler for SessionUdpHandler<'_> {
  fn should_stop(&self) -> bool {
    self.dead
      || self.ctx.inner.stop.is_aborted()
      || self.ctx.sess_stop.is_aborted()
      || self.ctx.path_stop.is_aborted()
  }

  fn on_bytes(&mut self, mut buf: BytesMut, meta: RxMeta) {
    if self.dead || self.ctx.path_stop.is_aborted() {
      return;
    }
    let now = Instant::now();
    let mut map = self.ctx.inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&self.ctx.sid) else {
      self.dead = true;
      return;
    };
    let Some(pid) = resolve_session_udp_path(entry, self.ctx, meta.src) else {
      self.dead = true;
      return;
    };
    let seg_len = usize::from(meta.gso_seg);
    let multi = seg_len > 0 && buf.len() > seg_len;
    while !buf.is_empty() {
      let take = if multi {
        seg_len.min(buf.len())
      } else {
        buf.len()
      };
      let mut seg = buf.split_to(take);
      let total = seg.len();
      if let Ok(plain) = entry
        .key
        .open_in_place_table(seg.as_mut(), true, &mut entry.rx_replay)
      {
        let plain_len = plain.len();
        let plain_start = total.saturating_sub(plain_len);
        seg.advance(plain_start);
        seg.truncate(plain_len);
        entry
          .io
          .deliver_plain_bytes(pid, seg.freeze(), meta.ecn, now);
      }
      if !multi {
        break;
      }
    }
    MuxInner::enqueue_dirty_locked(self.ctx.sid, entry, &self.ctx.inner.dirty_q);
    self.woke = true;
  }

  fn on_page(&mut self, page: SlabPage, meta: RxMeta) {
    if self.dead || self.ctx.path_stop.is_aborted() {
      return;
    }
    if deliver_session_udp_pkt(self.ctx, meta, page, Instant::now()) {
      self.woke = true;
    } else {
      self.dead = true;
    }
  }

  fn on_wake(&mut self) {
    if self.woke {
      self.woke = false;
      self.ctx.inner.wake();
    }
  }

  fn on_fatal(&mut self) {
    if !self.ctx.path_stop.is_aborted() {
      self.ctx.inner.mark_udp_link_lost(&self.ctx.link_rc);
    }
  }
}

pub(super) async fn spawn_mux_session_udp_rx(ctx: SessionUdpCtx) {
  let stop = async {
    let _ = select(
      ctx.inner.stop.aborted(),
      select(ctx.sess_stop.aborted(), ctx.path_stop.aborted()),
    )
    .await;
  };
  let mut handler = SessionUdpHandler {
    ctx: &ctx,
    woke: false,
    dead: false,
  };
  run_dgram_rx_loop(
    ctx.link_rc.as_ref(),
    &ctx.inner.pool,
    stop,
    OBFS_HDR_LEN,
    &mut handler,
  )
  .await;
}
