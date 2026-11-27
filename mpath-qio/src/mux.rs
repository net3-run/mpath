use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  io::Error as IoError,
  mem,
  net::SocketAddr,
  pin::pin,
  rc::{Rc, Weak},
  result::Result as StdResult,
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use ihash::{HashMap, HashMapExt};
use mpath_core::{
  Chunk, Error, MpConfig, MpSession, Result, Role, SessionState, SessionStats, StreamClass, TxSink,
  wire::{CloseReason, Header, PacketKind},
};
use mpath_link::{AsyncLink, LinkAddr, LinkId};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket, PunchProbeKind};
use qio::{
  Either,
  chan::{OneshotTx, TryRecvErr, TrySendErr},
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::{timeout, timeout_at},
  yield_now,
};

use super::{
  driver::{ConnView, RX_ARENA_CAP, SLAB_PREALLOC},
  shard::{ChunkTx, CmdRx, DgramTx, MpShardHandle, ShardCmd, SigRx, SigTx, shard_pair_full},
  slab::{LocalSlabPool, SlabPage},
  tcp::{TcpLink, TcpListener},
  udp::QioUdpLink,
};

const MUX_TICK_MAX: Duration = Duration::from_millis(25);
const MUX_SPIN_FLOOR: Duration = Duration::from_micros(150);
const MUX_TCP_ATTACH_TIMEOUT: Duration = Duration::from_secs(3);
const MUX_TCP_ATTACH_MAGIC: [u8; 4] = *b"UMXA";
const MUX_TCP_ATTACH_ACK: [u8; 4] = *b"UMXK";
const MUX_ATTACH_FRAME_LEN: usize = 12;
const MUX_TX_MMSG_BATCH: usize = 64;
const MUX_RX_DRAIN_MAX: usize = 64;
const MUX_PUB_INTERVAL: Duration = Duration::from_millis(20);
const MUX_SHRINK_INTERVAL: Duration = Duration::from_secs(5);
const MUX_DISCONNECT_DRAIN_MAX: Duration = Duration::from_millis(300);

#[derive(Clone)]
enum MuxTarget {
  Udp { link: Rc<QioUdpLink> },
  Tcp { link: Rc<TcpLink> },
}

struct ObfsMuxTxSink<'a> {
  pool: &'a LocalSlabPool,
  key: &'a ObfsKey,
  tx_ctr: &'a mut u64,
  bucket_li: &'a mut Vec<VecDeque<SlabPage>>,
  staged: Option<SlabPage>,
  did_tx: bool,
}

impl TxSink for ObfsMuxTxSink<'_> {
  #[inline]
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let total_cap = OBFS_HDR_LEN.checked_add(cap)?;
    let mut page = self.pool.take_for(total_cap)?;
    page.prepare_len(total_cap);
    self.staged = Some(page);
    self
      .staged
      .as_mut()
      .map(|p| &mut p.as_mut_slice()[OBFS_HDR_LEN..])
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    let Some(mut page) = self.staged.take() else {
      return false;
    };
    let ctr = *self.tx_ctr;
    *self.tx_ctr = ctr.wrapping_add(1);
    let total = match self.key.seal_in_place(false, ctr, page.as_mut_slice(), len) {
      Ok(n) => n,
      Err(_) => {
        self.pool.put(page);
        return false;
      }
    };
    page.truncate(total);
    if path_id >= self.bucket_li.len() {
      self.bucket_li.resize_with(path_id + 1, VecDeque::new);
    }
    self.bucket_li[path_id].push_back(page);
    self.did_tx = true;
    true
  }

  #[inline]
  fn abort(&mut self, _path_id: usize) {
    if let Some(page) = self.staged.take() {
      self.pool.put(page);
    }
  }
}

struct MuxEntry {
  key: ObfsKey,
  session: MpSession,
  tx_ctr: u64,
  bind_li: Vec<(MuxTarget, LinkAddr)>,
  udp_path_map: HashMap<(usize, LinkAddr), usize>,
  tx_bucket_li: Vec<VecDeque<SlabPage>>,
  tx_busy: Vec<bool>,
  pending_send: VecDeque<(u32, Bytes, bool)>,
  pending_chunk: Option<Chunk>,
  chunk_tx: ChunkTx,
  dgram_tx: DgramTx,
  cmd_rx: CmdRx,
  session_stop: Rc<AbortSource>,
  close_waiter_li: Vec<OneshotTx<()>>,
  disconnected_deadline: Option<Instant>,
  tx_close_deadline: Option<Instant>,
  last_pub: Instant,
  last_pub_state: u8,
  view: Rc<ConnView>,
}

impl MuxEntry {
  fn enqueue_send(&mut self, stream: u32, data: Bytes, fin: bool) -> StdResult<(), (Error, Bytes)> {
    self.session.queue_send_or_return(stream, data)?;
    if fin {
      let _ = self.session.finish_stream(stream);
    }
    Ok(())
  }

  fn apply_cmd_li(&mut self, now: Instant) {
    while let Some((stream, data, fin)) = self.pending_send.pop_front() {
      if let Err((Error::WindowFull, returned)) = self.enqueue_send(stream, data, fin) {
        self.pending_send.push_front((stream, returned, fin));
        return;
      }
    }
    if self.disconnected_deadline.is_some() {
      return;
    }
    loop {
      match self.cmd_rx.try_recv() {
        Ok(ShardCmd::Send { stream, data, fin }) => {
          if let Err((Error::WindowFull, returned)) = self.enqueue_send(stream, data, fin) {
            self.pending_send.push_back((stream, returned, fin));
            return;
          }
        }
        Ok(ShardCmd::SendDgram(data)) => {
          let _ = self.session.queue_datagram(data);
        }
        Ok(ShardCmd::SetClass { stream, class }) => {
          let _ = self.session.set_stream_class(stream, class);
        }
        Ok(ShardCmd::SwitchCc(mode)) => {
          self.session.set_congestion_mode(mode, now);
        }
        Ok(ShardCmd::Open {
          class,
          ordered,
          reply,
        }) => {
          let id = self.session.open_stream(class, ordered);
          let _ = reply.send(id);
        }
        Ok(ShardCmd::Close { reply }) => {
          self.close_waiter_li.push(reply);
          self.session.close(CloseReason::Normal, now);
        }
        Err(TryRecvErr::Empty) => return,
        Err(TryRecvErr::Closed) => {
          if self.disconnected_deadline.is_none() {
            self.disconnected_deadline = Some(now + MUX_DISCONNECT_DRAIN_MAX);
          }
          return;
        }
      }
    }
  }

  fn deliver_dgram_li(&mut self) {
    while let Some(dgram) = self.session.poll_datagram() {
      if self.dgram_tx.try_send(dgram).is_err() {
        return;
      }
    }
  }

  fn deliver_chunk_li(&mut self) {
    loop {
      let item = if let Some(c) = self.pending_chunk.take() {
        c
      } else {
        let Some(c) = self.session.poll_chunk() else {
          return;
        };
        c
      };
      if let Err(err) = self.chunk_tx.try_send(item) {
        if let TrySendErr::Full(returned) = err {
          self.pending_chunk = Some(returned);
        }
        return;
      }
    }
  }

  fn register_udp_path(
    &mut self,
    udp_idx: usize,
    link: Rc<QioUdpLink>,
    src: LinkAddr,
    now: Instant,
  ) -> Option<usize> {
    self.register_udp_path_with_id(udp_idx, udp_idx, link, src, now)
  }

  fn register_udp_path_with_id(
    &mut self,
    map_idx: usize,
    id_hint: usize,
    link: Rc<QioUdpLink>,
    src: LinkAddr,
    now: Instant,
  ) -> Option<usize> {
    let idx16 = u16::try_from(id_hint).ok()?;
    let meta = link.meta();
    let mtu = meta.mtu.saturating_sub(OBFS_HDR_LEN as u16);
    self.session.register_peer_addr(src);
    let path_id = self
      .session
      .add_path_with_meta(idx16, src, meta.caps, mtu, now)
      .ok()?;
    if path_id == self.bind_li.len() {
      self.bind_li.push((MuxTarget::Udp { link }, src));
    }
    self.udp_path_map.insert((map_idx, src), path_id);
    Some(path_id)
  }

  fn route_udp(
    &mut self,
    udp_idx: usize,
    link: &Rc<QioUdpLink>,
    src: LinkAddr,
    plain: &[u8],
    now: Instant,
  ) -> Option<usize> {
    if let Some(path_id) = self.udp_path_map.get(&(udp_idx, src)).copied() {
      return Some(path_id);
    }
    let header = Header::decode_slice(plain).ok()?;
    match self.session.state() {
      SessionState::Closed(_) => return None,
      SessionState::Handshaking => {
        if header.kind != PacketKind::Hello {
          return None;
        }
      }
      SessionState::Active => {
        if header.conv_id != self.session.conv() {
          return None;
        }
        if let Some((old_id, old_remote)) =
          self
            .session
            .find_rebind_path(udp_idx, src, header.path_slot)
        {
          if let Some(entry) = self.bind_li.get_mut(old_id) {
            *entry = (
              MuxTarget::Udp {
                link: Rc::clone(link),
              },
              src,
            );
          }
          self.udp_path_map.remove(&(udp_idx, old_remote));
          self.udp_path_map.insert((udp_idx, src), old_id);
          self.session.update_path_remote(old_id, src, now);
          return Some(old_id);
        }
      }
    }
    if self.session.path_li_len() < self.session.path_max() {
      return self.register_udp_path(udp_idx, Rc::clone(link), src, now);
    }
    // At path_max on Active sessions, rebind only a shared UDP pool path (`map_idx < 0x4000`).
    if self.session.is_active()
      && let Some((&old_key, &old_id)) = self
        .udp_path_map
        .iter()
        .find(|&(&(map_idx, _), _)| map_idx < 0x4000)
    {
      self.udp_path_map.remove(&old_key);
      if let Some(entry) = self.bind_li.get_mut(old_id) {
        *entry = (
          MuxTarget::Udp {
            link: Rc::clone(link),
          },
          src,
        );
      }
      self.udp_path_map.insert((udp_idx, src), old_id);
      self.session.update_path_remote(old_id, src, now);
      return Some(old_id);
    }
    None
  }

  fn attach_tcp_path(&mut self, link: Rc<TcpLink>, now: Instant) -> Option<usize> {
    let idx16 = u16::try_from(0x8000usize.saturating_add(self.bind_li.len())).ok()?;
    let meta = link.meta();
    let mtu = meta.mtu.saturating_sub(OBFS_HDR_LEN as u16);
    let remote = *link.remote_addr();
    self.session.register_peer_addr(remote);
    let path_id = self
      .session
      .add_path_with_meta(idx16, remote, meta.caps, mtu, now)
      .ok()?;
    if path_id == self.bind_li.len() {
      self.bind_li.push((MuxTarget::Tcp { link }, remote));
    }
    Some(path_id)
  }

  fn deliver_plain(&mut self, path_id: usize, plain: &[u8], rx_arena: &mut BytesMut, now: Instant) {
    let _ = if plain.len() >= 2
      && (plain[1] == PacketKind::Data.to_u8() || plain[1] == PacketKind::Datagram.to_u8())
    {
      if rx_arena.capacity() < plain.len() {
        *rx_arena = BytesMut::with_capacity(RX_ARENA_CAP.max(plain.len()));
      }
      rx_arena.extend_from_slice(plain);
      let frozen = rx_arena.split().freeze();
      self.session.on_datagram_bytes(path_id, frozen, now)
    } else {
      self.session.on_datagram(path_id, plain, now)
    };
  }
}

struct MuxInner {
  udp_li: Vec<Rc<QioUdpLink>>,
  tcp_listener_li: Vec<Rc<TcpListener>>,
  pool: LocalSlabPool,
  entry_map: RefCell<HashMap<u64, MuxEntry>>,
  sid_buf: RefCell<Vec<u64>>,
  dead_buf: RefCell<Vec<u64>>,
  rx_arena: RefCell<BytesMut>,
  wake_tx: SigTx,
  local_notify: Notify,
  stop: AbortSource,
  base: Instant,
  last_shrink: Cell<Instant>,
}

impl MuxInner {
  fn wake(&self) {
    self.local_notify.notify_one();
  }

  fn flush_udp_sync(&self, link: &QioUdpLink, remote: LinkAddr, queue: &mut VecDeque<SlabPage>) {
    while queue.len() >= 2 {
      let batch_cnt = queue.len().min(MUX_TX_MMSG_BATCH);
      let mut pkt_arr: [&[u8]; MUX_TX_MMSG_BATCH] = [&[]; MUX_TX_MMSG_BATCH];
      for (slot, page) in pkt_arr.iter_mut().zip(queue.iter()).take(batch_cnt) {
        *slot = page.as_slice();
      }
      match link.try_send_mmsg(&remote, &pkt_arr[..batch_cnt]) {
        Some(Ok(sent)) if sent > 0 => {
          for _ in 0..sent.min(batch_cnt) {
            if let Some(page) = queue.pop_front() {
              self.pool.put(page);
            }
          }
        }
        _ => break,
      }
    }
    while let Some(page) = queue.front() {
      match link.try_send_to(&remote, page.as_slice()) {
        Some(Ok(_)) => {
          if let Some(page) = queue.pop_front() {
            self.pool.put(page);
          }
        }
        _ => break,
      }
    }
  }

  fn dispatch_entry_tx(inner: &Rc<Self>, sid: u64, entry: &mut MuxEntry) {
    let path_cnt = entry.bind_li.len().min(entry.tx_bucket_li.len());
    if entry.tx_busy.len() < path_cnt {
      entry.tx_busy.resize(path_cnt, false);
    }
    for path_id in 0..path_cnt {
      if entry.tx_bucket_li[path_id].is_empty() || entry.tx_busy[path_id] {
        continue;
      }
      let Some((target, remote)) = entry.bind_li.get(path_id).cloned() else {
        entry.tx_bucket_li[path_id].clear();
        continue;
      };
      match &target {
        MuxTarget::Udp { link, .. } => {
          inner.flush_udp_sync(link, remote, &mut entry.tx_bucket_li[path_id]);
          if entry.tx_bucket_li[path_id].is_empty() {
            continue;
          }
        }
        MuxTarget::Tcp { .. } => {}
      }
      entry.tx_busy[path_id] = true;
      let inner_c = Rc::clone(inner);
      let sess_stop = Rc::clone(&entry.session_stop);
      let is_tcp = matches!(target, MuxTarget::Tcp { .. });
      spawn_local(async move {
        let mut stop_fut = pin!(inner_c.stop.aborted());
        let mut sess_stop_fut = pin!(sess_stop.aborted());
        'tx_loop: loop {
          let mut queue = {
            let mut map = inner_c.entry_map.borrow_mut();
            let Some(e) = map.get_mut(&sid) else {
              break;
            };
            e.tx_bucket_li
              .get_mut(path_id)
              .map(mem::take)
              .unwrap_or_default()
          };
          if queue.is_empty() {
            break;
          }
          while let Some(page) = queue.pop_front() {
            let fut = async {
              match &target {
                MuxTarget::Udp { link, .. } => link.send_to(&remote, page).await,
                MuxTarget::Tcp { link } => link.send_to(&remote, page).await,
              }
            };
            let res_page =
              match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), fut)).await {
                Either::Left(()) | Either::Right(Either::Left(())) => {
                  for rem in queue.drain(..) {
                    inner_c.pool.put(rem);
                  }
                  break 'tx_loop;
                }
                Either::Right(Either::Right(rp)) => rp,
              };
            inner_c.pool.put(res_page.1);
            if res_page.0.is_err() {
              for rem in queue.drain(..) {
                inner_c.pool.put(rem);
              }
              if is_tcp && let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid) {
                e.session.on_path_lost(path_id, Instant::now());
              }
              break 'tx_loop;
            }
          }
        }
        if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid)
          && let Some(busy) = e.tx_busy.get_mut(path_id)
        {
          *busy = false;
        }
        inner_c.wake();
      })
      .detach();
    }
  }

  fn handle_inbound_udp(
    self: &Rc<Self>,
    udp_idx: usize,
    src: LinkAddr,
    mut page: SlabPage,
    now: Instant,
  ) {
    let slice = page.as_mut_slice();
    let Some(sid) = ObfsKey::peek_session_id(slice) else {
      self.pool.put(page);
      return;
    };
    let mut map = self.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      self.pool.put(page);
      return;
    };
    let Ok(plain) = entry.key.open_in_place(slice) else {
      self.pool.put(page);
      return;
    };
    if let Ok(punch) = PunchPacket::decode_verify(plain) {
      if punch.kind == PunchProbeKind::Ping {
        let pong = punch.pong(sid);
        let ctr = entry.tx_ctr;
        entry.tx_ctr = ctr.wrapping_add(1);
        let key = entry.key;
        drop(map);
        let mut resp = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
        if pong.encode_to(&mut resp[OBFS_HDR_LEN..]).is_ok()
          && let Ok(n) = key.seal_in_place(false, ctr, &mut resp, PUNCH_PKT_LEN)
        {
          let link = Rc::clone(&self.udp_li[udp_idx]);
          if link.try_send_to(&src, &resp[..n]).is_none()
            && let Some(mut reply_page) = self.pool.take_for(n)
          {
            reply_page.copy_from(&resp[..n]);
            let inner_c = Rc::clone(self);
            spawn_local(async move {
              let (_, ret) = link.send_to(&src, reply_page).await;
              inner_c.pool.put(ret);
            })
            .detach();
          }
        }
      }
      self.pool.put(page);
      return;
    }

    let link = Rc::clone(&self.udp_li[udp_idx]);
    if let Some(path_id) = entry.route_udp(udp_idx, &link, src, plain, now) {
      let mut arena = self.rx_arena.borrow_mut();
      entry.deliver_plain(path_id, plain, &mut arena, now);
    }
    self.pool.put(page);
  }

  fn drive_all(inner: &Rc<Self>, now: Instant) -> (Option<Instant>, bool) {
    let mut next_dl: Option<Instant> = None;
    let mut did_any_tx = false;
    let mut sid_li = inner.sid_buf.borrow_mut();
    sid_li.clear();
    sid_li.extend(inner.entry_map.borrow().keys().copied());
    let mut dead_li = inner.dead_buf.borrow_mut();
    dead_li.clear();
    for &sid in sid_li.iter() {
      let mut map = inner.entry_map.borrow_mut();
      let Some(entry) = map.get_mut(&sid) else {
        continue;
      };
      entry.apply_cmd_li(now);
      if let Some(dl) = entry.disconnected_deadline
        && !entry.session.is_closed()
        && (now >= dl || (entry.pending_send.is_empty() && !entry.session.has_tx_backlog()))
      {
        entry.session.close(CloseReason::Normal, now);
      }
      entry.deliver_dgram_li();
      entry.deliver_chunk_li();

      let mut sink = ObfsMuxTxSink {
        pool: &inner.pool,
        key: &entry.key,
        tx_ctr: &mut entry.tx_ctr,
        bucket_li: &mut entry.tx_bucket_li,
        staged: None,
        did_tx: false,
      };
      entry.session.poll_transmit_into(now, &mut sink);
      if sink.did_tx {
        did_any_tx = true;
        Self::dispatch_entry_tx(inner, sid, entry);
      }

      let state_tag = match entry.session.state() {
        SessionState::Handshaking => 0u8,
        SessionState::Active => 1u8,
        SessionState::Closed(_) => 2u8,
      };
      if state_tag != entry.last_pub_state
        || now.saturating_duration_since(entry.last_pub) >= MUX_PUB_INTERVAL
      {
        entry.last_pub_state = state_tag;
        entry.last_pub = now;
        entry.view.publish(&entry.session);
      }

      let tx_idle =
        entry.tx_busy.iter().all(|b| !*b) && entry.tx_bucket_li.iter().all(VecDeque::is_empty);
      let session_closed = entry.session.is_closed() && !entry.session.close_pending();
      let ready_close = if !session_closed {
        entry.tx_close_deadline = None;
        false
      } else if tx_idle {
        true
      } else {
        let dl = *entry
          .tx_close_deadline
          .get_or_insert(now + MUX_DISCONNECT_DRAIN_MAX);
        now >= dl
      };
      if ready_close {
        for waiter in entry.close_waiter_li.drain(..) {
          let _ = waiter.send(());
        }
        dead_li.push(sid);
      } else if let Some(t) = entry.session.next_timer(now)
        && next_dl.is_none_or(|b| t < b)
      {
        next_dl = Some(t);
      }
    }
    if !dead_li.is_empty() {
      let mut map = inner.entry_map.borrow_mut();
      for &sid in dead_li.iter() {
        if let Some(mut entry) = map.remove(&sid) {
          entry.session_stop.abort();
          for q in &mut entry.tx_bucket_li {
            for p in q.drain(..) {
              inner.pool.put(p);
            }
          }
        }
      }
    }
    if now.saturating_duration_since(inner.last_shrink.get()) >= MUX_SHRINK_INTERVAL {
      inner.last_shrink.set(now);
      let now_ns = now.saturating_duration_since(inner.base).as_nanos() as u64;
      let _ = inner.pool.trim_idle_rss(now_ns);
    }
    (next_dl, did_any_tx)
  }
}

/// Handle to one registered session inside [`QioMpMux`].
pub struct MuxSessionHandle {
  session_id: u64,
  handle: MpShardHandle,
  view: Rc<ConnView>,
  mux: Weak<MuxInner>,
}

impl MuxSessionHandle {
  #[must_use]
  pub const fn session_id(&self) -> u64 {
    self.session_id
  }

  /// Borrowed inner shard handle for advanced stream usage.
  #[must_use]
  pub const fn handle(&self) -> &MpShardHandle {
    &self.handle
  }

  /// Unreliable datagram send.
  pub async fn send_datagram(&self, data: Bytes) -> Result<()> {
    self.handle.send_datagram(data).await
  }

  /// Non-blocking unreliable datagram send.
  pub fn try_send_datagram(&self, data: Bytes) -> Result<()> {
    self.handle.try_send_datagram(data)
  }

  /// Receives next unreliable datagram.
  pub async fn recv_datagram(&self) -> Option<Bytes> {
    self.handle.recv_datagram().await
  }

  /// Non-blocking unreliable datagram receive.
  pub fn try_recv_datagram(&self) -> Option<Bytes> {
    self.handle.try_recv_datagram()
  }

  /// Opens an ordered/unordered reliable stream.
  pub async fn open_stream(&self, class: StreamClass, ordered: bool) -> Result<u32> {
    self.handle.open_stream(class, ordered).await
  }

  /// Sends stream bytes.
  pub async fn send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    self.handle.send(stream, data, fin).await
  }

  /// Receives next stream chunk.
  pub async fn recv(&self) -> Option<Chunk> {
    self.handle.recv().await
  }

  /// Gracefully closes this session.
  pub async fn close(&self) -> Result<()> {
    self.handle.close().await
  }

  /// Returns `true` once the session handshake completed and the connection is active.
  #[must_use]
  pub fn is_established(&self) -> bool {
    self.view.state() == 1
  }

  /// Waits until client completes handshake on this session.
  pub async fn wait_established(&self, dur: Duration) -> Result<u32> {
    timeout(dur, async {
      loop {
        let wait = self.view.state_notify.notified();
        match self.view.state() {
          1 => return Ok(self.view.conv.get()),
          2 => return Err(Error::Handshake),
          _ => wait.await,
        }
      }
    })
    .await
    .map_err(|_| Error::Handshake)?
  }

  /// Timestamp of last valid inbound packet for this session.
  #[must_use]
  pub fn last_recv_at(&self) -> Instant {
    self.view.last_recv_at.get()
  }

  /// Latest smallest SRTT measured across live paths.
  #[must_use]
  pub fn srtt(&self) -> Duration {
    self.view.stats.borrow().srtt
  }

  /// Current session stats snapshot.
  #[must_use]
  pub fn stats(&self) -> SessionStats {
    *self.view.stats.borrow()
  }

  /// Current path count registered on this session.
  #[must_use]
  pub fn path_cnt(&self) -> usize {
    self
      .mux
      .upgrade()
      .and_then(|m| {
        m.entry_map
          .borrow()
          .get(&self.session_id)
          .map(|e| e.session.path_cnt())
      })
      .unwrap_or(0)
  }
}

/// Multi-session `qio` reactor multiplexing obfuscated UDP and shared TCP ports by `ObfsKey::session_id()`.
pub struct QioMpMux {
  inner: Rc<MuxInner>,
}

impl Drop for QioMpMux {
  fn drop(&mut self) {
    self.inner.stop.abort();
  }
}

impl QioMpMux {
  /// Starts a single-thread multiplexer over pre-bound `udp_li` and `tcp_listener_li`.
  pub fn new(udp_li: Vec<QioUdpLink>, tcp_listener_li: Vec<TcpListener>) -> Result<Self> {
    if udp_li.is_empty() && tcp_listener_li.is_empty() {
      return Err(Error::NoPath);
    }
    let (_, _, _, _, _, _, wake_tx, wake_rx) = shard_pair_full();
    let now = Instant::now();
    let inner = Rc::new(MuxInner {
      udp_li: udp_li.into_iter().map(Rc::new).collect(),
      tcp_listener_li: tcp_listener_li.into_iter().map(Rc::new).collect(),
      pool: LocalSlabPool::new(SLAB_PREALLOC),
      entry_map: RefCell::new(HashMap::new()),
      sid_buf: RefCell::new(Vec::new()),
      dead_buf: RefCell::new(Vec::new()),
      rx_arena: RefCell::new(BytesMut::with_capacity(RX_ARENA_CAP)),
      wake_tx,
      local_notify: Notify::new(),
      stop: AbortSource::new(),
      base: now,
      last_shrink: Cell::new(now),
    });
    spawn_mux_tasks(Rc::clone(&inner), wake_rx);
    Ok(Self { inner })
  }

  /// Bound local UDP socket addresses across all shared UDP sockets.
  #[must_use]
  pub fn udp_addr_li(&self) -> Vec<LinkAddr> {
    self.inner.udp_li.iter().map(|l| *l.local()).collect()
  }

  /// Bound local UDP ports across all shared UDP sockets.
  #[must_use]
  pub fn udp_port_li(&self) -> Vec<u16> {
    self
      .inner
      .udp_li
      .iter()
      .filter_map(|l| l.local().to_socket_addr().ok().map(|sa| sa.port()))
      .collect()
  }

  /// Bound local TCP ports across all shared TCP fallback listeners.
  #[must_use]
  pub fn tcp_port_li(&self) -> Vec<u16> {
    self
      .inner
      .tcp_listener_li
      .iter()
      .filter_map(|l| l.local_addr().to_socket_addr().ok().map(|sa| sa.port()))
      .collect()
  }

  /// Number of currently active registered sessions.
  #[must_use]
  pub fn session_cnt(&self) -> usize {
    self.inner.entry_map.borrow().len()
  }

  /// Returns `true` while `session_id` is registered and still completing handshake.
  #[must_use]
  pub fn is_session_pending(&self, session_id: u64) -> bool {
    self
      .inner
      .entry_map
      .borrow()
      .get(&session_id)
      .is_some_and(|e| !e.session.is_active())
  }

  /// Registers a new server-side session keyed by `key.session_id()`.
  pub fn register(&self, key: ObfsKey, cfg: MpConfig) -> Result<MuxSessionHandle> {
    let sid = key.session_id();
    if self.inner.entry_map.borrow().contains_key(&sid) {
      return Err(Error::Conv);
    }
    let now = Instant::now();
    // Punched or inbound routes are attached dynamically per peer endpoint; do not advertise
    // mixed-family local UDP ports inside HelloAck.
    let mut session = MpSession::new(Role::Server, cfg, Vec::new(), now)?;
    session.mark_expanded();
    let (cmd_tx, cmd_rx, chunk_tx, chunk_rx, dgram_tx, dgram_rx, ..) = shard_pair_full();
    let view = Rc::new(ConnView::new());
    view.publish(&session);
    let entry = MuxEntry {
      key,
      session,
      tx_ctr: 0,
      bind_li: Vec::new(),
      udp_path_map: HashMap::new(),
      tx_bucket_li: Vec::new(),
      tx_busy: Vec::new(),
      pending_send: VecDeque::new(),
      pending_chunk: None,
      chunk_tx,
      dgram_tx,
      cmd_rx,
      session_stop: Rc::new(AbortSource::new()),
      close_waiter_li: Vec::new(),
      disconnected_deadline: None,
      tx_close_deadline: None,
      last_pub: now,
      last_pub_state: 0,
      view: Rc::clone(&view),
    };
    self.inner.entry_map.borrow_mut().insert(sid, entry);
    self.inner.wake();
    let handle = MpShardHandle::from_parts(cmd_tx, chunk_rx, dgram_rx, self.inner.wake_tx.clone());
    Ok(MuxSessionHandle {
      session_id: sid,
      handle,
      view,
      mux: Rc::downgrade(&self.inner),
    })
  }

  /// Attaches an already-connected obfuscation-ready TCP stream (e.g. from synchronized
  /// TCP simultaneous open) to an active registered session and pumps inbound frames.
  pub fn attach_tcp_link(&self, session_id: u64, link: TcpLink) -> Result<usize> {
    let link_rc = Rc::new(link);
    let (path_id, sess_stop) = {
      let mut map = self.inner.entry_map.borrow_mut();
      let Some(entry) = map.get_mut(&session_id) else {
        return Err(Error::Conv);
      };
      let pid = entry
        .attach_tcp_path(Rc::clone(&link_rc), Instant::now())
        .ok_or(Error::NoPath)?;
      (pid, Rc::clone(&entry.session_stop))
    };
    self.inner.wake();
    let inner_c = Rc::clone(&self.inner);
    spawn_local(async move {
      spawn_mux_tcp_rx(inner_c, sess_stop, session_id, path_id, link_rc).await;
    })
    .detach();
    Ok(path_id)
  }

  /// Attaches a session-dedicated punched UDP socket (e.g. from symmetric NAT spray on
  /// the server host) directly into `session_id` and pumps inbound obfuscated datagrams.
  pub fn attach_udp_link(
    &self,
    session_id: u64,
    link: QioUdpLink,
    remote: LinkAddr,
  ) -> Result<usize> {
    let link_rc = Rc::new(link);
    let (path_id, map_idx, sess_stop) = {
      let mut map = self.inner.entry_map.borrow_mut();
      let Some(entry) = map.get_mut(&session_id) else {
        return Err(Error::Conv);
      };
      let map_idx = 0x4000usize.saturating_add(entry.bind_li.len());
      let path_id = entry
        .register_udp_path_with_id(
          map_idx,
          map_idx,
          Rc::clone(&link_rc),
          remote,
          Instant::now(),
        )
        .ok_or(Error::NoPath)?;
      (path_id, map_idx, Rc::clone(&entry.session_stop))
    };
    self.inner.wake();
    let inner_c = Rc::clone(&self.inner);
    spawn_local(async move {
      spawn_mux_session_udp_rx(inner_c, sess_stop, session_id, map_idx, path_id, link_rc).await;
    })
    .detach();
    Ok(path_id)
  }

  /// Force-removes a session (for disconnect timeout cleanup).
  pub fn unregister(&self, session_id: u64) -> bool {
    let removed = self.inner.entry_map.borrow_mut().remove(&session_id);
    if let Some(mut entry) = removed {
      entry.view.state.set(2);
      entry.view.state_notify.notify_waiter_li();
      entry.session_stop.abort();
      for q in &mut entry.tx_bucket_li {
        for page in q.drain(..) {
          self.inner.pool.put(page);
        }
      }
      true
    } else {
      false
    }
  }

  /// Sends one obfuscated `PunchPacket` from shared `udp_li[udp_idx]` to `dst`.
  pub fn send_punch(
    &self,
    session_id: u64,
    udp_idx: usize,
    dst: LinkAddr,
    pkt: PunchPacket,
  ) -> Result<()> {
    let Some(link) = self.inner.udp_li.get(udp_idx).cloned() else {
      return Err(Error::NoPath);
    };
    let (key, ctr) = {
      let mut map = self.inner.entry_map.borrow_mut();
      let Some(entry) = map.get_mut(&session_id) else {
        return Err(Error::NoPath);
      };
      let ctr = entry.tx_ctr;
      entry.tx_ctr = ctr.wrapping_add(1);
      (entry.key, ctr)
    };
    let mut raw = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
    pkt
      .encode_to(&mut raw[OBFS_HDR_LEN..])
      .map_err(|_| Error::Frame)?;
    let n = key
      .seal_in_place(false, ctr, &mut raw, PUNCH_PKT_LEN)
      .map_err(|_| Error::Frame)?;
    if link.try_send_to(&dst, &raw[..n]).is_none()
      && let Some(mut page) = self.inner.pool.take_for(n)
    {
      page.copy_from(&raw[..n]);
      let inner_c = Rc::clone(&self.inner);
      spawn_local(async move {
        let (_, ret) = link.send_to(&dst, page).await;
        inner_c.pool.put(ret);
      })
      .detach();
    }
    Ok(())
  }
}

/// Dials a remote [`QioMpMux`] shared TCP fallback listener and authenticates via `key`.
pub async fn dial_mux_tcp(
  addr: SocketAddr,
  key: ObfsKey,
  dur: Duration,
) -> Result<ObfsLink<TcpLink, SlabPage>> {
  let sid = key.session_id();
  let mut req = [0u8; MUX_ATTACH_FRAME_LEN];
  req[..4].copy_from_slice(&MUX_TCP_ATTACH_MAGIC);
  req[4..12].copy_from_slice(&sid.to_le_bytes());

  let tcp = timeout(dur, TcpLink::connect(addr, LinkId(0)))
    .await
    .map_err(|_| Error::Handshake)?
    .map_err(|e| Error::Io(IoError::other(e)))?;
  let obfs = ObfsLink::new(tcp, key, true);
  let pool = LocalSlabPool::new(2);
  let mut tx_page = pool.take_for(64).ok_or(Error::NoPath)?;
  tx_page.copy_from(&req);
  let remote = obfs.inner().remote_addr();
  let (send_res, _) = timeout(dur, obfs.send_to(remote, tx_page))
    .await
    .map_err(|_| Error::Handshake)?;
  send_res.map_err(|e| Error::Io(IoError::other(e)))?;

  let rx_page = pool.take_for(64).ok_or(Error::NoPath)?;
  let (rx_res, got_page) = timeout(dur, obfs.recv_from(rx_page))
    .await
    .map_err(|_| Error::Handshake)?;
  let (n, _) = rx_res.map_err(|e| Error::Io(IoError::other(e)))?;
  let ack = &got_page.as_slice()[..n];
  if ack.len() != MUX_ATTACH_FRAME_LEN
    || ack[..4] != MUX_TCP_ATTACH_ACK
    || ack[4..12] != sid.to_le_bytes()
  {
    return Err(Error::Handshake);
  }
  Ok(obfs)
}

fn spawn_mux_tasks(inner: Rc<MuxInner>, wake_rx: SigRx) {
  for (udp_idx, link) in inner.udp_li.iter().enumerate() {
    let inner_c = Rc::clone(&inner);
    let link_c = Rc::clone(link);
    spawn_local(async move {
      let mut stop_fut = pin!(inner_c.stop.aborted());
      let mut cap = usize::from(link_c.meta().mtu).max(1600) + OBFS_HDR_LEN + 64;
      if cap < 2048 {
        cap = 2048;
      }
      loop {
        let Some(mut page) = inner_c.pool.take_for(cap) else {
          break;
        };
        let rx_fut = link_c.recv_from(page);
        let outcome = select(stop_fut.as_mut(), rx_fut).await;
        let (res, returned) = match outcome {
          Either::Left(()) => break,
          Either::Right(pair) => pair,
        };
        page = returned;
        match res {
          Ok((n, src)) => {
            page.truncate(n);
            inner_c.handle_inbound_udp(udp_idx, src, page, Instant::now());
            for _ in 1..MUX_RX_DRAIN_MAX {
              let Some(mut extra) = inner_c.pool.take_for(cap) else {
                break;
              };
              extra.prepare_for_rx();
              let extra_res = link_c.try_recv_from(extra.as_mut_slice());
              match extra_res {
                Some(Ok((m, s))) => {
                  extra.truncate(m);
                  inner_c.handle_inbound_udp(udp_idx, s, extra, Instant::now());
                }
                Some(Err(_)) | None => {
                  inner_c.pool.put(extra);
                  break;
                }
              }
            }
            inner_c.wake();
          }
          Err(ref e) if e.is_would_block() => {
            inner_c.pool.put(page);
          }
          Err(_) => {
            inner_c.pool.put(page);
            break;
          }
        }
      }
    })
    .detach();
  }

  for listener in &inner.tcp_listener_li {
    let inner_c = Rc::clone(&inner);
    let listener_c = Rc::clone(listener);
    spawn_local(async move {
      let mut stop_fut = pin!(inner_c.stop.aborted());
      let mut next_id = 1u32;
      loop {
        let accept_fut = listener_c.accept(LinkId(next_id));
        let link = match select(stop_fut.as_mut(), accept_fut).await {
          Either::Left(()) => break,
          Either::Right(Ok(l)) => l,
          Either::Right(Err(_)) => break,
        };
        next_id = next_id.wrapping_add(1);
        let inner_conn = Rc::clone(&inner_c);
        spawn_local(async move {
          handle_mux_tcp_conn(inner_conn, link).await;
        })
        .detach();
      }
    })
    .detach();
  }

  spawn_local(async move {
    let mut now = Instant::now();
    loop {
      if inner.stop.is_aborted() {
        break;
      }
      while wake_rx.try_recv().is_ok() {}
      let (next_timer, did_tx) = MuxInner::drive_all(&inner, now);
      let horizon = now + MUX_TICK_MAX;
      let target = next_timer.map_or(horizon, |at| at.min(horizon));
      if target <= now && did_tx {
        yield_now().await;
        now = Instant::now();
        continue;
      }
      let effective = target.max(now + MUX_SPIN_FLOOR);
      let _ = timeout_at(
        effective,
        select(inner.local_notify.notified(), wake_rx.recv()),
      )
      .await;
      now = Instant::now();
    }
  })
  .detach();
}

async fn handle_mux_tcp_conn(inner: Rc<MuxInner>, link: TcpLink) {
  let Some(page) = inner.pool.take_for(256) else {
    return;
  };
  let Ok((res, mut page)) = timeout(MUX_TCP_ATTACH_TIMEOUT, link.recv_from(page)).await else {
    return;
  };
  let Ok((n, _)) = res else {
    inner.pool.put(page);
    return;
  };
  page.truncate(n);
  let Some(sid) = ObfsKey::peek_session_id(page.as_slice()) else {
    inner.pool.put(page);
    return;
  };
  let key_opt = {
    let mut map = inner.entry_map.borrow_mut();
    map.get_mut(&sid).map(|e| {
      let ctr = e.tx_ctr;
      e.tx_ctr = ctr.wrapping_add(1);
      (e.key, ctr)
    })
  };
  let Some((key, ctr)) = key_opt else {
    inner.pool.put(page);
    return;
  };
  let ok_attach = key.open_in_place(page.as_mut_slice()).is_ok_and(|plain| {
    plain.len() == MUX_ATTACH_FRAME_LEN
      && plain[..4] == MUX_TCP_ATTACH_MAGIC
      && plain[4..12] == sid.to_le_bytes()
  });
  inner.pool.put(page);
  if !ok_attach {
    return;
  }

  let Some(mut ack_page) = inner.pool.take_for(64) else {
    return;
  };
  let mut payload = [0u8; MUX_ATTACH_FRAME_LEN];
  payload[..4].copy_from_slice(&MUX_TCP_ATTACH_ACK);
  payload[4..12].copy_from_slice(&sid.to_le_bytes());
  ack_page.prepare_len(OBFS_HDR_LEN + MUX_ATTACH_FRAME_LEN);
  let Ok(sealed_len) = key.seal_into(false, ctr, &payload, ack_page.as_mut_slice()) else {
    inner.pool.put(ack_page);
    return;
  };
  ack_page.truncate(sealed_len);
  let remote = link.remote_addr();
  let (send_res, returned) = link.send_to(remote, ack_page).await;
  inner.pool.put(returned);
  if send_res.is_err() {
    return;
  }

  let link_rc = Rc::new(link);
  let attached_opt = {
    let mut map = inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      return;
    };
    entry
      .attach_tcp_path(Rc::clone(&link_rc), Instant::now())
      .map(|pid| (pid, Rc::clone(&entry.session_stop)))
  };
  let Some((path_id, sess_stop)) = attached_opt else {
    return;
  };
  inner.wake();
  spawn_mux_tcp_rx(inner, sess_stop, sid, path_id, link_rc).await;
}

async fn spawn_mux_tcp_rx(
  inner: Rc<MuxInner>,
  sess_stop: Rc<AbortSource>,
  sid: u64,
  path_id: usize,
  link_rc: Rc<TcpLink>,
) {
  // Pump inbound obfuscated frames on this attached TCP connection until closed or unregistered.
  let mut stop_fut = pin!(inner.stop.aborted());
  let mut sess_stop_fut = pin!(sess_stop.aborted());
  loop {
    let Some(page) = inner.pool.take_for(2048) else {
      break;
    };
    let rx_fut = link_rc.recv_from(page);
    let (res, mut page) =
      match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), rx_fut)).await {
        Either::Left(()) | Either::Right(Either::Left(())) => break,
        Either::Right(Either::Right(pair)) => pair,
      };
    let Ok((n, _)) = res else {
      inner.pool.put(page);
      if let Some(e) = inner.entry_map.borrow_mut().get_mut(&sid) {
        e.session.on_path_lost(path_id, Instant::now());
      }
      inner.wake();
      break;
    };
    page.truncate(n);
    {
      let mut map = inner.entry_map.borrow_mut();
      let Some(entry) = map.get_mut(&sid) else {
        inner.pool.put(page);
        break;
      };
      if let Ok(plain) = entry.key.open_in_place(page.as_mut_slice()) {
        let mut arena = inner.rx_arena.borrow_mut();
        entry.deliver_plain(path_id, plain, &mut arena, Instant::now());
      }
    }
    inner.pool.put(page);
    inner.wake();
  }
}

async fn spawn_mux_session_udp_rx(
  inner: Rc<MuxInner>,
  sess_stop: Rc<AbortSource>,
  sid: u64,
  map_idx: usize,
  default_path_id: usize,
  link_rc: Rc<QioUdpLink>,
) {
  let mut stop_fut = pin!(inner.stop.aborted());
  let mut sess_stop_fut = pin!(sess_stop.aborted());
  let cap = (usize::from(link_rc.meta().mtu).max(1600) + OBFS_HDR_LEN + 64).max(2048);
  loop {
    let Some(mut page) = inner.pool.take_for(cap) else {
      break;
    };
    let rx_fut = link_rc.recv_from(page);
    let (res, returned) =
      match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), rx_fut)).await {
        Either::Left(()) | Either::Right(Either::Left(())) => break,
        Either::Right(Either::Right(pair)) => pair,
      };
    page = returned;
    match res {
      Ok((n, src)) => {
        page.truncate(n);
        let deliver_res = {
          let mut map = inner.entry_map.borrow_mut();
          let Some(entry) = map.get_mut(&sid) else {
            inner.pool.put(page);
            break;
          };
          if let Ok(plain) = entry.key.open_in_place(page.as_mut_slice()) {
            let pid = entry
              .udp_path_map
              .get(&(map_idx, src))
              .copied()
              .unwrap_or(default_path_id);
            let mut arena = inner.rx_arena.borrow_mut();
            entry.deliver_plain(pid, plain, &mut arena, Instant::now());
          }
          true
        };
        inner.pool.put(page);
        if !deliver_res {
          break;
        }
        inner.wake();
      }
      Err(ref e) if e.is_would_block() => {
        inner.pool.put(page);
      }
      Err(_) => {
        inner.pool.put(page);
        break;
      }
    }
  }
}
