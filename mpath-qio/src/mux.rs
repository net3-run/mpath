use std::{
  cell::{Cell, RefCell},
  cmp::Reverse,
  collections::{BinaryHeap, VecDeque},
  io::{Error as IoError, ErrorKind},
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
  Chunk, Error, MpConfig, MpSession, PathStat, Result, Role, SessionState, SessionStats,
  StreamClass, TxSink,
  wire::{CloseReason, Header, PacketKind},
};
use mpath_link::{AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, RxMeta};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink, ReplayTable, SENDER_SEQ_MASK};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket, PunchProbeKind};
use qio::{
  Either,
  buf::SizeClass,
  chan::{TryRecvErr, TrySendErr},
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout, timeout_at},
  yield_now,
};

use super::{
  driver::ConnView,
  pump::{
    BytesRxDrainBuf, BytesRxStep, RX_ARENA_CAP, RxDrainBuf, SLAB_PREALLOC, TxProgress, close_due,
    flush_queue_async, flush_queue_sync, is_fatal_rx_err, recv_bytes_step, tx_drained,
  },
  shard::{
    ChunkTx, CloseTx, CmdRx, DgramTx, MpShardHandle, ShardCmd, SigRx, SigTx, close_chan,
    shard_data_chan_li, sig_chan,
  },
  slab::{LocalSlabPool, SlabPage},
  tcp::{TcpLink, TcpListener},
  udp::QioUdpLink,
};

const MUX_SIG_CAP: usize = 4096;
const MUX_SPIN_FLOOR: Duration = Duration::from_micros(150);
const MUX_BURST_ROUND_MAX: u16 = 4;
const MUX_TCP_ATTACH_TIMEOUT: Duration = Duration::from_secs(3);
const MUX_TCP_ATTACH_MAGIC: [u8; 4] = *b"UMXA";
const MUX_TCP_ATTACH_ACK: [u8; 4] = *b"UMXK";
const MUX_ATTACH_FRAME_LEN: usize = 12;
/// Recent TCP attach counters retained per session; replayed attach frames must
/// stay rejected even after the replay table evicts a dead sender slot.
const MUX_ATTACH_CTR_MAX: usize = 64;
const MUX_PUB_INTERVAL: Duration = Duration::from_millis(20);
const MUX_SHRINK_INTERVAL: Duration = Duration::from_secs(5);
const MUX_DISCONNECT_DRAIN_MAX: Duration = Duration::from_millis(300);
/// Bound on flushing queued stream bytes after an explicit `close()` request.
const MUX_CLOSE_FLUSH_MAX: Duration = Duration::from_secs(5);

/// Largest slab block the arena pool can hand out (see `SizeClass::K64`).
const RX_PAGE_CAP_MAX: usize = SizeClass::K64.block_size();

/// Reserves the next server transmit sequence. The 40-bit space must never
/// wrap: reusing a nonce with the session key would leak the keystream.
#[inline]
fn take_tx_ctr(ctr: &mut u64) -> Option<u64> {
  let cur = *ctr;
  if cur & SENDER_SEQ_MASK == SENDER_SEQ_MASK {
    return None;
  }
  *ctr = cur + 1;
  Some(cur)
}

/// Largest obfuscated frame page for a carrier MTU: the link MTU payload plus
/// the obfs header, floored at the attach handshake frame and capped at the
/// largest allocatable slab block.
///
/// The cap matters: `mtu + OBFS_HDR_LEN` exceeds the pool's biggest size class
/// for MTUs above 65516, so `LocalSlabPool::take_for` would return `None` and
/// the attached-TCP RX pump would stop without ever reporting the path lost.
#[must_use]
#[inline]
pub fn tcp_rx_cap(mtu: u16) -> usize {
  usize::from(mtu)
    .saturating_add(OBFS_HDR_LEN)
    .clamp(OBFS_HDR_LEN + MUX_ATTACH_FRAME_LEN, RX_PAGE_CAP_MAX)
}

#[derive(Clone)]
enum MuxTarget {
  Udp { link: Rc<QioUdpLink> },
  Tcp { link: Rc<TcpLink> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TimerNode {
  at: Instant,
  sid: u64,
  epoch: u64,
}

struct ObfsMuxTxSink<'a> {
  pool: &'a LocalSlabPool,
  key: &'a ObfsKey,
  tx_ctr: &'a mut u64,
  bucket_li: &'a mut Vec<VecDeque<SlabPage>>,
  staged: Option<SlabPage>,
  did_tx: bool,
  exhausted: bool,
}

impl TxSink for ObfsMuxTxSink<'_> {
  #[inline]
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let total_cap = OBFS_HDR_LEN.checked_add(cap)?;
    let mut page = self.pool.take_for(total_cap)?;
    page.reserve_head(OBFS_HDR_LEN, cap);
    self.staged = Some(page);
    self.staged.as_mut().map(SlabPage::as_mut_slice)
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    let Some(mut page) = self.staged.take() else {
      return false;
    };
    page.truncate(len);
    if !page.unadvance(OBFS_HDR_LEN) {
      self.pool.put(page);
      return false;
    }
    let Some(ctr) = take_tx_ctr(self.tx_ctr) else {
      self.pool.put(page);
      self.exhausted = true;
      return false;
    };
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

/// Routing state reused across the segments of one coalesced GRO receive.
///
/// All segments of a GRO run share `(udp_idx, src)`, so the session id and its
/// resolved path stay valid for the whole run: the entry map is borrowed once
/// and `udp_path_map` is probed once instead of per segment.
#[derive(Default)]
struct UdpSegRx {
  sid: u64,
  path_id: Option<usize>,
}

/// Lookup context for one inbound UDP datagram or GRO run.
///
/// Created once per receive (one `entry_map` borrow, one link `Rc` clone) and
/// handed to every segment of the run.
struct UdpRx<'a> {
  map: &'a mut HashMap<u64, MuxEntry>,
  cache: UdpSegRx,
  udp_idx: usize,
  link: Rc<QioUdpLink>,
  src: LinkAddr,
  ecn: u8,
  now: Instant,
}

struct MuxEntry {
  key: ObfsKey,
  rx_replay: ReplayTable,
  attach_ctr_li: VecDeque<u64>,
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
  close_tx: CloseTx,
  disconnected_deadline: Option<Instant>,
  close_cmd_deadline: Option<Instant>,
  tx_close_deadline: Option<Instant>,
  last_pub: Instant,
  last_pub_state: u8,
  last_pub_busy: bool,
  dirty: bool,
  timer_gen: u64,
  timer_at: Option<Instant>,
  /// TCP attach slots reserved before the ACK write completes.
  tcp_reserved: usize,
  view: Rc<ConnView>,
}

impl MuxEntry {
  fn enqueue_send(&mut self, stream: u32, data: Bytes, fin: bool) -> StdResult<(), (Error, Bytes)> {
    self.session.queue_send_or_return(stream, data)?;
    if fin && let Err(err) = self.session.finish_stream(stream) {
      log::warn!("stream {stream} finish dropped: {err:?}");
    }
    Ok(())
  }

  fn apply_cmd_li(&mut self, now: Instant) {
    while let Some((stream, data, fin)) = self.pending_send.pop_front() {
      match self.enqueue_send(stream, data, fin) {
        Err((Error::WindowFull, returned)) => {
          self.pending_send.push_front((stream, returned, fin));
          return;
        }
        Err((err, _)) => log::warn!("stream {stream} send dropped: {err:?}"),
        Ok(()) => {}
      }
    }
    if self.disconnected_deadline.is_some() {
      return;
    }
    loop {
      match self.cmd_rx.try_recv() {
        Ok(ShardCmd::Send { stream, data, fin }) => match self.enqueue_send(stream, data, fin) {
          Err((Error::WindowFull, returned)) => {
            self.pending_send.push_back((stream, returned, fin));
            return;
          }
          Err((err, _)) => log::warn!("stream {stream} send dropped: {err:?}"),
          Ok(()) => {}
        },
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
        Ok(ShardCmd::Close) => {
          self
            .close_cmd_deadline
            .get_or_insert(now + MUX_CLOSE_FLUSH_MAX);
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

  fn deliver_plain(
    &mut self,
    path_id: usize,
    plain: &[u8],
    ecn: u8,
    rx_arena: &mut BytesMut,
    now: Instant,
  ) {
    let accepted = if plain.len() >= 2
      && (plain[1] == PacketKind::Data.to_u8() || plain[1] == PacketKind::Datagram.to_u8())
    {
      if rx_arena.capacity() - rx_arena.len() < plain.len() {
        *rx_arena = BytesMut::with_capacity(RX_ARENA_CAP.max(plain.len()));
      }
      let len = plain.len();
      rx_arena.extend_from_slice(plain);
      let frozen = rx_arena.split_to(len).freeze();
      self.session.on_datagram_bytes(path_id, frozen, now)
    } else {
      self.session.on_datagram(path_id, plain, now)
    };
    if let Ok(n) = accepted
      && n > 0
      && (ecn & 0x03) == 0x03
    {
      self.session.on_ecn_ce(path_id, now);
    }
  }

  fn deliver_plain_bytes(&mut self, path_id: usize, raw: Bytes, ecn: u8, now: Instant) {
    let accepted = self.session.on_datagram_bytes(path_id, raw, now);
    if let Ok(n) = accepted
      && n > 0
      && (ecn & 0x03) == 0x03
    {
      self.session.on_ecn_ce(path_id, now);
    }
  }
}

struct MuxInner {
  udp_li: Vec<Rc<QioUdpLink>>,
  tcp_listener_li: Vec<Rc<TcpListener>>,
  pool: LocalSlabPool,
  entry_map: RefCell<HashMap<u64, MuxEntry>>,
  dirty_q: RefCell<VecDeque<u64>>,
  timer_heap: RefCell<BinaryHeap<Reverse<TimerNode>>>,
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

  /// Marks every session path riding `link` lost after a fatal UDP RX error.
  fn mark_udp_link_lost(&self, link: &Rc<QioUdpLink>) {
    let now = Instant::now();
    let mut map = self.entry_map.borrow_mut();
    for (&sid, entry) in map.iter_mut() {
      let mut lost = false;
      for (path_id, (target, _)) in entry.bind_li.iter().enumerate() {
        if let MuxTarget::Udp { link: bound } = target
          && Rc::ptr_eq(bound, link)
        {
          entry.session.on_path_lost(path_id, now);
          lost = true;
        }
      }
      if lost {
        Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
      }
    }
  }

  #[inline]
  fn enqueue_dirty_locked(sid: u64, entry: &mut MuxEntry, dirty_q: &RefCell<VecDeque<u64>>) {
    if !entry.dirty {
      entry.dirty = true;
      dirty_q.borrow_mut().push_back(sid);
    }
  }

  fn mark_dirty(&self, sid: u64) {
    if let Some(entry) = self.entry_map.borrow_mut().get_mut(&sid) {
      Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
    }
  }

  fn mark_all_dirty(&self) {
    let mut map = self.entry_map.borrow_mut();
    for (&sid, entry) in map.iter_mut() {
      Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
    }
  }

  fn update_timer(&self, sid: u64, entry: &mut MuxEntry, desired: Option<Instant>) {
    if entry.timer_at == desired {
      return;
    }
    entry.timer_at = desired;
    entry.timer_gen = entry.timer_gen.wrapping_add(1);
    if let Some(at) = desired {
      self.timer_heap.borrow_mut().push(Reverse(TimerNode {
        at,
        sid,
        epoch: entry.timer_gen,
      }));
    }
  }

  fn compact_timer_heap(&self) {
    let heap_len = self.timer_heap.borrow().len();
    let entry_cnt = self.entry_map.borrow().len();
    if heap_len <= entry_cnt * 4 + 256 {
      return;
    }
    let map = self.entry_map.borrow();
    let mut heap = self.timer_heap.borrow_mut();
    let mut fresh = BinaryHeap::with_capacity(map.len());
    for (&sid, entry) in map.iter() {
      if let Some(at) = entry.timer_at {
        fresh.push(Reverse(TimerNode {
          at,
          sid,
          epoch: entry.timer_gen,
        }));
      }
    }
    *heap = fresh;
  }

  fn pop_expired_timers(&self, now: Instant) {
    let mut map = self.entry_map.borrow_mut();
    let mut heap = self.timer_heap.borrow_mut();
    while let Some(&Reverse(node)) = heap.peek() {
      if node.at > now {
        break;
      }
      heap.pop();
      if let Some(entry) = map.get_mut(&node.sid)
        && entry.timer_at == Some(node.at)
        && entry.timer_gen == node.epoch
      {
        entry.timer_at = None;
        Self::enqueue_dirty_locked(node.sid, entry, &self.dirty_q);
      }
    }
  }

  fn next_timer_deadline(&self) -> Option<Instant> {
    let map = self.entry_map.borrow();
    let mut heap = self.timer_heap.borrow_mut();
    while let Some(&Reverse(node)) = heap.peek() {
      if let Some(entry) = map.get(&node.sid)
        && entry.timer_at == Some(node.at)
        && entry.timer_gen == node.epoch
      {
        return Some(node.at);
      }
      heap.pop();
    }
    None
  }

  fn dispatch_entry_tx(inner: &Rc<Self>, sid: u64, entry: &mut MuxEntry, now: Instant) {
    let path_cnt = entry.bind_li.len().min(entry.tx_bucket_li.len());
    if entry.tx_busy.len() < path_cnt {
      entry.tx_busy.resize(path_cnt, false);
    }
    for path_id in 0..path_cnt {
      if entry.tx_bucket_li[path_id].is_empty() || entry.tx_busy[path_id] {
        continue;
      }
      let Some((target, remote)) = entry.bind_li.get(path_id).cloned() else {
        for page in entry.tx_bucket_li[path_id].drain(..) {
          inner.pool.put(page);
        }
        continue;
      };
      if let MuxTarget::Udp { ref link } = target {
        let mut emsg = false;
        let progress = flush_queue_sync(
          link.as_ref(),
          remote,
          &inner.pool,
          &mut entry.tx_bucket_li[path_id],
          |pkt_len| {
            emsg = true;
            entry
              .session
              .on_path_emsgsize(path_id, pkt_len.saturating_sub(OBFS_HDR_LEN), now);
          },
        );
        if emsg {
          Self::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
        }
        match progress {
          TxProgress::Drained => continue,
          TxProgress::Fatal => {
            for page in entry.tx_bucket_li[path_id].drain(..) {
              inner.pool.put(page);
            }
            entry.session.on_path_lost(path_id, Instant::now());
            Self::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
            continue;
          }
          TxProgress::Blocked => {}
        }
      }
      entry.tx_busy[path_id] = true;
      let inner_c = Rc::clone(inner);
      let sess_stop = Rc::clone(&entry.session_stop);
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
          match &target {
            MuxTarget::Udp { link } => {
              let flush_fut = flush_queue_async(
                link.as_ref(),
                remote,
                &inner_c.pool,
                &mut queue,
                |pkt_len| {
                  if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid) {
                    e.session.on_path_emsgsize(
                      path_id,
                      pkt_len.saturating_sub(OBFS_HDR_LEN),
                      Instant::now(),
                    );
                    MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
                    inner_c.wake();
                  }
                },
              );
              match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), flush_fut)).await {
                Either::Left(()) | Either::Right(Either::Left(())) => {
                  for rem in queue.drain(..) {
                    inner_c.pool.put(rem);
                  }
                  break 'tx_loop;
                }
                Either::Right(Either::Right(fatal)) => {
                  if fatal {
                    if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid) {
                      e.session.on_path_lost(path_id, Instant::now());
                      MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
                    }
                    inner_c.wake();
                    break 'tx_loop;
                  }
                }
              }
            }
            MuxTarget::Tcp { link } => {
              let flush_fut =
                flush_queue_async(link.as_ref(), remote, &inner_c.pool, &mut queue, |_| {});
              match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), flush_fut)).await {
                Either::Left(()) | Either::Right(Either::Left(())) => {
                  for rem in queue.drain(..) {
                    inner_c.pool.put(rem);
                  }
                  break 'tx_loop;
                }
                Either::Right(Either::Right(fatal)) => {
                  if fatal {
                    if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid) {
                      e.session.on_path_lost(path_id, Instant::now());
                      MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
                    }
                    inner_c.wake();
                    break 'tx_loop;
                  }
                }
              }
            }
          }
        }
        if let Some(e) = inner_c.entry_map.borrow_mut().get_mut(&sid) {
          if let Some(busy) = e.tx_busy.get_mut(path_id) {
            *busy = false;
          }
          MuxInner::enqueue_dirty_locked(sid, e, &inner_c.dirty_q);
        }
        inner_c.wake();
      })
      .detach();
    }
  }

  fn process_udp_segment(self: &Rc<Self>, rx: &mut UdpRx<'_>, seg: &mut [u8]) {
    let Some(sid) = ObfsKey::peek_session_id(seg) else {
      rx.cache.path_id = None;
      return;
    };
    let Some(entry) = rx.map.get_mut(&sid) else {
      rx.cache.path_id = None;
      return;
    };
    let Ok(plain) = entry
      .key
      .open_in_place_table(seg, true, &mut entry.rx_replay)
    else {
      rx.cache.path_id = None;
      return;
    };
    if plain.len() == PUNCH_PKT_LEN
      && let Ok(punch) = PunchPacket::decode_verify(plain)
    {
      if punch.kind == PunchProbeKind::Ping {
        let pong = punch.pong(sid);
        let Some(ctr) = take_tx_ctr(&mut entry.tx_ctr) else {
          entry.session.close(CloseReason::Shutdown, rx.now);
          return;
        };
        let key = entry.key;
        let mut resp = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
        if pong.encode_to(&mut resp[OBFS_HDR_LEN..]).is_ok()
          && let Ok(n) = key.seal_in_place(false, ctr, &mut resp, PUNCH_PKT_LEN)
          && rx.link.try_send_to(&rx.src, &resp[..n]).is_none()
          && let Some(mut reply_page) = self.pool.take_for(n)
        {
          reply_page.copy_from(&resp[..n]);
          let inner_c = Rc::clone(self);
          let link_c = Rc::clone(&rx.link);
          let src = rx.src;
          spawn_local(async move {
            let (_, ret) = link_c.send_to(&src, reply_page).await;
            inner_c.pool.put(ret);
          })
          .detach();
        }
      }
      return;
    }

    let path_id = match rx.cache.path_id {
      Some(path_id) if rx.cache.sid == sid => path_id,
      _ => {
        rx.cache.sid = sid;
        match entry.route_udp(rx.udp_idx, &rx.link, rx.src, plain, rx.now) {
          Some(path_id) => {
            rx.cache.path_id = Some(path_id);
            path_id
          }
          None => {
            rx.cache.path_id = None;
            return;
          }
        }
      }
    };
    let mut arena = self.rx_arena.borrow_mut();
    entry.deliver_plain(path_id, plain, rx.ecn, &mut arena, rx.now);
    Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
  }

  fn process_udp_segment_bytes(self: &Rc<Self>, rx: &mut UdpRx<'_>, mut seg: BytesMut) {
    let Some(sid) = ObfsKey::peek_session_id(&seg) else {
      rx.cache.path_id = None;
      return;
    };
    let Some(entry) = rx.map.get_mut(&sid) else {
      rx.cache.path_id = None;
      return;
    };
    let seg_len = seg.len();
    let Ok(plain) = entry
      .key
      .open_in_place_table(seg.as_mut(), true, &mut entry.rx_replay)
    else {
      rx.cache.path_id = None;
      return;
    };
    let plain_len = plain.len();
    let plain_start = seg_len.saturating_sub(plain_len);
    if plain_len == PUNCH_PKT_LEN
      && let Ok(punch) = PunchPacket::decode_verify(plain)
    {
      if punch.kind == PunchProbeKind::Ping {
        let pong = punch.pong(sid);
        let Some(ctr) = take_tx_ctr(&mut entry.tx_ctr) else {
          entry.session.close(CloseReason::Shutdown, rx.now);
          return;
        };
        let key = entry.key;
        let mut resp = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
        if pong.encode_to(&mut resp[OBFS_HDR_LEN..]).is_ok()
          && let Ok(n) = key.seal_in_place(false, ctr, &mut resp, PUNCH_PKT_LEN)
          && rx.link.try_send_to(&rx.src, &resp[..n]).is_none()
          && let Some(mut reply_page) = self.pool.take_for(n)
        {
          reply_page.copy_from(&resp[..n]);
          let inner_c = Rc::clone(self);
          let link_c = Rc::clone(&rx.link);
          let src = rx.src;
          spawn_local(async move {
            let (_, ret) = link_c.send_to(&src, reply_page).await;
            inner_c.pool.put(ret);
          })
          .detach();
        }
      }
      return;
    }

    let path_id = match rx.cache.path_id {
      Some(path_id) if rx.cache.sid == sid => path_id,
      _ => {
        rx.cache.sid = sid;
        match entry.route_udp(rx.udp_idx, &rx.link, rx.src, plain, rx.now) {
          Some(path_id) => {
            rx.cache.path_id = Some(path_id);
            path_id
          }
          None => {
            rx.cache.path_id = None;
            return;
          }
        }
      }
    };
    let mut body = seg.split_off(plain_start);
    body.truncate(plain_len);
    entry.deliver_plain_bytes(path_id, body.freeze(), rx.ecn, rx.now);
    Self::enqueue_dirty_locked(sid, entry, &self.dirty_q);
  }

  fn handle_inbound_udp_bytes(
    self: &Rc<Self>,
    udp_idx: usize,
    meta: RxMeta,
    mut bytes: BytesMut,
    now: Instant,
  ) {
    let Some(link) = self.udp_li.get(udp_idx).cloned() else {
      return;
    };
    let seg_len = usize::from(meta.gso_seg);
    let mut map = self.entry_map.borrow_mut();
    let mut rx = UdpRx {
      map: &mut map,
      cache: UdpSegRx::default(),
      udp_idx,
      link,
      src: meta.src,
      ecn: meta.ecn,
      now,
    };
    if seg_len > 0 && bytes.len() > seg_len {
      while !bytes.is_empty() {
        let take = seg_len.min(bytes.len());
        let seg = bytes.split_to(take);
        self.process_udp_segment_bytes(&mut rx, seg);
      }
    } else {
      self.process_udp_segment_bytes(&mut rx, bytes);
    }
  }

  fn handle_inbound_udp(
    self: &Rc<Self>,
    udp_idx: usize,
    meta: RxMeta,
    mut page: SlabPage,
    now: Instant,
  ) {
    let Some(link) = self.udp_li.get(udp_idx).cloned() else {
      self.pool.put(page);
      return;
    };
    let seg_len = usize::from(meta.gso_seg);
    let mut map = self.entry_map.borrow_mut();
    let mut rx = UdpRx {
      map: &mut map,
      cache: UdpSegRx::default(),
      udp_idx,
      link,
      src: meta.src,
      ecn: meta.ecn,
      now,
    };
    let slice = page.as_mut_slice();
    if seg_len > 0 && slice.len() > seg_len {
      for seg in slice.chunks_mut(seg_len) {
        self.process_udp_segment(&mut rx, seg);
      }
    } else {
      self.process_udp_segment(&mut rx, slice);
    }
    drop(rx);
    self.pool.put(page);
  }

  /// Drives one dirty session and returns `(did_tx, want_yield)`.
  fn drive_one(inner: &Rc<Self>, sid: u64, now: Instant) -> (bool, bool) {
    let mut map = inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      return (false, false);
    };
    entry.dirty = false;
    entry.apply_cmd_li(now);
    // Close after queued writes flush/ack or once a grace window expires.
    let close_ready = !entry.session.is_closed() && {
      let pending_empty = entry.pending_send.is_empty();
      entry
        .close_cmd_deadline
        .is_some_and(|dl| close_due(&entry.session, pending_empty, now, dl))
        || entry
          .disconnected_deadline
          .is_some_and(|dl| close_due(&entry.session, pending_empty, now, dl))
    };
    if close_ready {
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
      exhausted: false,
    };
    entry.session.poll_transmit_into(now, &mut sink);
    let did_tx = sink.did_tx;
    let exhausted = sink.exhausted;
    drop(sink);
    if exhausted {
      log::error!("mux session {sid} nonce space exhausted; closing");
      entry.session.close(CloseReason::Shutdown, now);
    }
    if did_tx {
      Self::dispatch_entry_tx(inner, sid, entry, now);
    }

    let state_tag = match entry.session.state() {
      SessionState::Handshaking => 0u8,
      SessionState::Active => 1u8,
      SessionState::Closed(_) => 2u8,
    };
    let drained_to_idle =
      entry.last_pub_busy && tx_drained(&entry.session, entry.pending_send.is_empty());
    if state_tag != entry.last_pub_state
      || drained_to_idle
      || now.saturating_duration_since(entry.last_pub) >= MUX_PUB_INTERVAL
    {
      entry.last_pub_state = state_tag;
      entry.last_pub = now;
      entry.last_pub_busy = entry.view.publish(&entry.session);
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
      if let Some(mut removed) = map.remove(&sid) {
        while removed.cmd_rx.try_recv().is_ok() {}
        drop(removed.close_tx);
        removed.session_stop.abort();
        for q in &mut removed.tx_bucket_li {
          for p in q.drain(..) {
            inner.pool.put(p);
          }
        }
      }
      return (did_tx, false);
    }

    let mut desired = entry.session.next_timer(now);
    if !entry.session.is_closed()
      && let Some(dis) = entry.disconnected_deadline
    {
      desired = Some(desired.map_or(dis, |cur| cur.min(dis)));
    }
    if let Some(close_dl) = entry.tx_close_deadline {
      desired = Some(desired.map_or(close_dl, |cur| cur.min(close_dl)));
    }
    if entry.pending_chunk.is_some() && !entry.chunk_tx.is_full() {
      // A full `chunk_tx` deferred a decoded chunk; retry the delivery now that
      // the receiver drained, and only fall back to a spin timer if it refills.
      entry.deliver_chunk_li();
      if entry.pending_chunk.is_some() {
        let retry = now + MUX_SPIN_FLOOR;
        desired = Some(desired.map_or(retry, |cur| cur.min(retry)));
      }
    }

    if desired.is_some_and(|t| t <= now) {
      if did_tx {
        Self::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
        inner.update_timer(sid, entry, None);
        return (true, true);
      }
      inner.update_timer(sid, entry, Some(now + MUX_SPIN_FLOOR));
    } else {
      inner.update_timer(sid, entry, desired);
    }
    (did_tx, false)
  }

  /// Processes expired timers and queued dirty sessions in O(dirty + log M);
  /// returns `(did_any_tx, want_yield)`.
  fn drive_dirty(inner: &Rc<Self>, now: Instant) -> (bool, bool) {
    inner.pop_expired_timers(now);
    let batch_cnt = inner.dirty_q.borrow().len();
    let mut did_any_tx = false;
    let mut want_yield = false;
    for _ in 0..batch_cnt {
      let Some(sid) = inner.dirty_q.borrow_mut().pop_front() else {
        break;
      };
      let (did_tx, yield_req) = Self::drive_one(inner, sid, now);
      did_any_tx |= did_tx;
      want_yield |= yield_req;
    }
    inner.compact_timer_heap();
    let is_empty = inner.entry_map.borrow().is_empty();
    if (is_empty && batch_cnt > 0)
      || now.saturating_duration_since(inner.last_shrink.get()) >= MUX_SHRINK_INTERVAL
    {
      inner.last_shrink.set(now);
      let now_ns = now.saturating_duration_since(inner.base).as_nanos() as u64;
      let _ = inner.pool.trim_idle_rss(now_ns);
    }
    (did_any_tx, want_yield)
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

  /// Copies the per-path snapshots published by this session's driver into `out`.
  pub fn path_stat_into(&self, out: &mut Vec<PathStat>) {
    out.clear();
    out.extend_from_slice(&self.view.path_stat.borrow());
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
    let (wake_tx, wake_rx) = sig_chan(MUX_SIG_CAP);
    let now = Instant::now();
    let inner = Rc::new(MuxInner {
      udp_li: udp_li.into_iter().map(Rc::new).collect(),
      tcp_listener_li: tcp_listener_li.into_iter().map(Rc::new).collect(),
      pool: LocalSlabPool::new(SLAB_PREALLOC),
      entry_map: RefCell::new(HashMap::new()),
      dirty_q: RefCell::new(VecDeque::new()),
      timer_heap: RefCell::new(BinaryHeap::new()),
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

  /// True while a session with `session_id` is registered (handshaking or established).
  #[must_use]
  pub fn has_session(&self, session_id: u64) -> bool {
    self.inner.entry_map.borrow().contains_key(&session_id)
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
    let (cmd_tx, cmd_rx, chunk_tx, chunk_rx, dgram_tx, dgram_rx) = shard_data_chan_li();
    let (close_tx, close_rx) = close_chan();
    let view = Rc::new(ConnView::new());
    let last_pub_busy = view.publish(&session);
    let entry = MuxEntry {
      key,
      // Grows on demand to cover 84 symmetric-NAT probes plus live paths.
      rx_replay: ReplayTable::new(),
      attach_ctr_li: VecDeque::new(),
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
      close_tx,
      disconnected_deadline: None,
      close_cmd_deadline: None,
      tx_close_deadline: None,
      last_pub: now,
      last_pub_state: 0,
      last_pub_busy,
      dirty: false,
      timer_gen: 0,
      timer_at: None,
      tcp_reserved: 0,
      view: Rc::clone(&view),
    };
    self.inner.entry_map.borrow_mut().insert(sid, entry);
    self.inner.mark_dirty(sid);
    self.inner.wake();
    let handle = MpShardHandle::from_parts(
      cmd_tx,
      chunk_rx,
      dgram_rx,
      self.inner.wake_tx.clone(),
      sid,
      close_rx,
    );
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
      MuxInner::enqueue_dirty_locked(session_id, entry, &self.inner.dirty_q);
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
      MuxInner::enqueue_dirty_locked(session_id, entry, &self.inner.dirty_q);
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
      while entry.cmd_rx.try_recv().is_ok() {}
      drop(entry.close_tx);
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
      let Some(ctr) = take_tx_ctr(&mut entry.tx_ctr) else {
        return Err(Error::Closed(CloseReason::Shutdown));
      };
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
      let mut rx_buf = RxDrainBuf::new(link_c.meta(), OBFS_HDR_LEN);
      let mut bytes_buf = BytesRxDrainBuf::new(link_c.meta(), OBFS_HDR_LEN);
      let mut batch_ok = link_c.meta().caps.contains(LinkCaps::BATCH_RECV);
      let mut bytes_ok = true;
      let mut first_page = BytesMut::new();
      loop {
        if batch_ok {
          let now = Instant::now();
          match bytes_buf.drain_after_first(link_c.as_ref(), |bytes, extra_meta| {
            inner_c.handle_inbound_udp_bytes(udp_idx, extra_meta, bytes, now);
          }) {
            Some(n) if n > 0 => {
              inner_c.wake();
              if inner_c.stop.is_aborted() {
                break;
              }
              continue;
            }
            Some(_) => {}
            None => {
              batch_ok = false;
            }
          }
        }
        if bytes_ok {
          let now = Instant::now();
          let step = recv_bytes_step(
            link_c.as_ref(),
            stop_fut.as_mut(),
            &mut bytes_buf,
            &mut first_page,
            |bytes, extra_meta| {
              inner_c.handle_inbound_udp_bytes(udp_idx, extra_meta, bytes, now);
            },
          )
          .await;
          match step {
            BytesRxStep::Filled => {
              inner_c.wake();
              continue;
            }
            BytesRxStep::BatchUnsupported => {
              batch_ok = false;
              inner_c.wake();
              continue;
            }
            BytesRxStep::Unsupported => {
              bytes_ok = false;
            }
            BytesRxStep::Stopped => break,
            BytesRxStep::Failed(err) => {
              let fatal = is_fatal_rx_err(&err, false);
              if fatal {
                inner_c.mark_udp_link_lost(&link_c);
              }
              if inner_c.stop.is_aborted() || fatal {
                break;
              }
              let retry_now = matches!(
                err,
                LinkError::Io(ref io_err)
                  if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
              );
              if !retry_now {
                let _ = select(stop_fut.as_mut(), sleep(Duration::from_millis(1))).await;
              }
              continue;
            }
          }
        }
        let page = rx_buf.alloc_page(&inner_c.pool);
        let rx_fut = link_c.recv_meta_from(page);
        let Either::Right((res, mut page)) = select(stop_fut.as_mut(), rx_fut).await else {
          break;
        };
        match res {
          Ok(meta) => {
            let now = Instant::now();
            page.truncate(meta.len);
            inner_c.handle_inbound_udp(udp_idx, meta, page, now);
            if batch_ok {
              let drained = bytes_buf.drain_after_first(link_c.as_ref(), |bytes, extra_meta| {
                inner_c.handle_inbound_udp_bytes(udp_idx, extra_meta, bytes, now);
              });
              if drained.is_none() {
                batch_ok = false;
              }
            }
            if !batch_ok {
              rx_buf.drain_after_first(link_c.as_ref(), &inner_c.pool, |extra_page, extra_meta| {
                inner_c.handle_inbound_udp(udp_idx, extra_meta, extra_page, now);
              });
            }
            inner_c.wake();
          }
          Err(err) => {
            inner_c.pool.put(page);
            let fatal = is_fatal_rx_err(&err, false);
            if fatal {
              inner_c.mark_udp_link_lost(&link_c);
            }
            if inner_c.stop.is_aborted() || fatal {
              break;
            }
            let retry_now = matches!(
              err,
              LinkError::Io(ref io_err)
                if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
            );
            if !retry_now {
              let _ = select(stop_fut.as_mut(), sleep(Duration::from_millis(1))).await;
            }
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
    let mut stop_fut = pin!(inner.stop.aborted());
    let mut burst_round = 0u16;
    let mut now = Instant::now();
    loop {
      if inner.stop.is_aborted() {
        break;
      }
      let saturated = wake_rx.len() >= MUX_SIG_CAP - 64;
      let mut drained = 0usize;
      while let Ok(sid) = wake_rx.try_recv() {
        inner.mark_dirty(sid);
        drained += 1;
      }
      if saturated || drained >= MUX_SIG_CAP / 2 {
        inner.mark_all_dirty();
      }
      let (_, want_yield) = MuxInner::drive_dirty(&inner, now);
      if !inner.dirty_q.borrow().is_empty() {
        if want_yield || burst_round >= MUX_BURST_ROUND_MAX {
          burst_round = 0;
          if matches!(
            select(stop_fut.as_mut(), yield_now()).await,
            Either::Left(())
          ) {
            break;
          }
        } else {
          burst_round += 1;
        }
        now = Instant::now();
        continue;
      }
      burst_round = 0;
      let wake_outcome = match inner.next_timer_deadline() {
        Some(dl) => {
          let wait_fut = timeout_at(
            dl.max(now + MUX_SPIN_FLOOR),
            select(inner.local_notify.notified(), wake_rx.recv()),
          );
          match select(stop_fut.as_mut(), wait_fut).await {
            Either::Left(()) => break,
            Either::Right(Ok(sel)) => Some(sel),
            Either::Right(Err(_)) => None,
          }
        }
        None => {
          match select(
            stop_fut.as_mut(),
            select(inner.local_notify.notified(), wake_rx.recv()),
          )
          .await
          {
            Either::Left(()) => break,
            Either::Right(sel) => Some(sel),
          }
        }
      };
      if let Some(Either::Right(Ok(sid))) = wake_outcome {
        inner.mark_dirty(sid);
      }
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
  let attach_opt = {
    let mut map = inner.entry_map.borrow_mut();
    let Some(entry) = map.get_mut(&sid) else {
      drop(map);
      inner.pool.put(page);
      return;
    };
    let Some((from_client, attach_ctr)) = entry.key.extract_nonce_ctr(page.as_slice()) else {
      drop(map);
      inner.pool.put(page);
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
  inner.pool.put(page);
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
    inner.pool.put(ack_page);
    return;
  };
  ack_page.truncate(sealed_len);
  if !try_reserve_tcp_slot(&inner, sid) {
    inner.pool.put(ack_page);
    return;
  }
  let slot_guard = TcpSlotGuard { inner: &inner, sid };
  // The peer requires the ACK to be the first frame on this TCP stream, so it
  // must precede attach/enqueue; the capacity precheck above ensures attach
  // cannot fail after the ACK is committed.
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
      .map(|pid| {
        MuxInner::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
        (pid, Rc::clone(&entry.session_stop))
      })
  };
  let Some((path_id, sess_stop)) = attached_opt else {
    return;
  };
  drop(slot_guard);
  inner.wake();
  spawn_mux_tcp_rx(inner, sess_stop, sid, path_id, link_rc).await;
}

/// Reserves one TCP attach slot, returning `false` when the session is gone or
/// already at `path_max`. The reactor is single-threaded, so the reservation
/// made here cannot be overtaken before the ACK await completes.
fn try_reserve_tcp_slot(inner: &MuxInner, sid: u64) -> bool {
  let mut map = inner.entry_map.borrow_mut();
  let Some(entry) = map.get_mut(&sid) else {
    return false;
  };
  if entry.session.path_li_len() + entry.tcp_reserved >= entry.session.path_max() {
    return false;
  }
  entry.tcp_reserved += 1;
  true
}

/// Releases a TCP attach reservation on drop so every early exit (send error,
/// vanished session, failed attach, cancelled task) gives the slot back.
struct TcpSlotGuard<'a> {
  inner: &'a MuxInner,
  sid: u64,
}

impl Drop for TcpSlotGuard<'_> {
  fn drop(&mut self) {
    if let Some(entry) = self.inner.entry_map.borrow_mut().get_mut(&self.sid) {
      entry.tcp_reserved = entry.tcp_reserved.saturating_sub(1);
    }
  }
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
  let rx_cap = tcp_rx_cap(link_rc.meta().mtu);
  loop {
    let Some(page) = inner.pool.take_for(rx_cap) else {
      // Never leave the session believing this path is alive when the reader
      // can no longer allocate a page for it.
      if let Some(e) = inner.entry_map.borrow_mut().get_mut(&sid) {
        e.session.on_path_lost(path_id, Instant::now());
        MuxInner::enqueue_dirty_locked(sid, e, &inner.dirty_q);
      }
      inner.wake();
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
        MuxInner::enqueue_dirty_locked(sid, e, &inner.dirty_q);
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
      if let Ok(plain) =
        entry
          .key
          .open_in_place_table(page.as_mut_slice(), true, &mut entry.rx_replay)
      {
        let mut arena = inner.rx_arena.borrow_mut();
        entry.deliver_plain(path_id, plain, 0, &mut arena, Instant::now());
        MuxInner::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
      }
    }
    inner.pool.put(page);
    inner.wake();
  }
}

fn deliver_session_udp_pkt(
  inner: &Rc<MuxInner>,
  sid: u64,
  map_idx: usize,
  default_path_id: usize,
  meta: RxMeta,
  mut page: SlabPage,
  now: Instant,
) -> bool {
  let mut map = inner.entry_map.borrow_mut();
  let Some(entry) = map.get_mut(&sid) else {
    drop(map);
    inner.pool.put(page);
    return false;
  };
  let pid = entry
    .udp_path_map
    .get(&(map_idx, meta.src))
    .copied()
    .unwrap_or(default_path_id);
  let mut arena = inner.rx_arena.borrow_mut();
  let slice = page.as_mut_slice();
  let seg_len = usize::from(meta.gso_seg);
  if seg_len > 0 && slice.len() > seg_len {
    for seg in slice.chunks_mut(seg_len) {
      if let Ok(plain) = entry
        .key
        .open_in_place_table(seg, true, &mut entry.rx_replay)
      {
        entry.deliver_plain(pid, plain, meta.ecn, &mut arena, now);
      }
    }
  } else if let Ok(plain) = entry
    .key
    .open_in_place_table(slice, true, &mut entry.rx_replay)
  {
    entry.deliver_plain(pid, plain, meta.ecn, &mut arena, now);
  }
  MuxInner::enqueue_dirty_locked(sid, entry, &inner.dirty_q);
  drop(arena);
  drop(map);
  inner.pool.put(page);
  true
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
  let mut rx_buf = RxDrainBuf::new(link_rc.meta(), OBFS_HDR_LEN);
  loop {
    let page = rx_buf.alloc_page(&inner.pool);
    let rx_fut = link_rc.recv_meta_from(page);
    let (res, mut returned) =
      match select(stop_fut.as_mut(), select(sess_stop_fut.as_mut(), rx_fut)).await {
        Either::Left(()) | Either::Right(Either::Left(())) => break,
        Either::Right(Either::Right(pair)) => pair,
      };
    match res {
      Ok(meta) => {
        let now = Instant::now();
        returned.truncate(meta.len);
        let mut alive =
          deliver_session_udp_pkt(&inner, sid, map_idx, default_path_id, meta, returned, now);
        if !alive {
          break;
        }
        rx_buf.drain_after_first(link_rc.as_ref(), &inner.pool, |extra_page, extra_meta| {
          if alive {
            alive = deliver_session_udp_pkt(
              &inner,
              sid,
              map_idx,
              default_path_id,
              extra_meta,
              extra_page,
              now,
            );
          } else {
            inner.pool.put(extra_page);
          }
        });
        inner.wake();
        if !alive {
          break;
        }
      }
      Err(err) => {
        inner.pool.put(returned);
        let fatal = is_fatal_rx_err(&err, false);
        if fatal {
          inner.mark_udp_link_lost(&link_rc);
        }
        if inner.stop.is_aborted() || fatal {
          break;
        }
        let retry_now = matches!(
          err,
          LinkError::Io(ref io_err)
            if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
        );
        if !retry_now {
          let _ = select(
            stop_fut.as_mut(),
            select(sess_stop_fut.as_mut(), sleep(Duration::from_millis(1))),
          )
          .await;
        }
      }
    }
  }
}
