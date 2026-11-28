use std::{
  cell::{Cell, Ref, RefCell, RefMut},
  collections::VecDeque,
  io::ErrorKind,
  mem,
  rc::Rc,
  result::Result as StdResult,
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use ihash::{HashMap, HashSet};
use mpath_core::{
  Chunk, Error, MpSession, PathStat, Role, SessionState, SessionStats, TxSink,
  wire::{CloseReason, Header, PacketKind},
};
use mpath_link::{AsyncLink, Error as LinkError, LinkAddr, LinkCaps, RxMeta};
use mpath_punch::PunchedPath;
use qio::{
  Either,
  chan::{TryRecvErr, TrySendErr},
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout_at},
  yield_now,
};

use super::{
  pump::{
    BytesRxDrainBuf, RX_ARENA_CAP, RxDrainBuf, TxProgress, close_due, flush_queue_async,
    flush_queue_sync, is_fatal_rx_err, tx_drained,
  },
  shard::{CloseTx, CmdRx, DgramTx, ShardCmd, SigRx},
  slab::{LocalSlabPool, SlabPage},
};

/// Sub-ms sleep floor when `next_timer` sits in the past yet nothing could be emitted.
const SPIN_FLOOR: Duration = Duration::from_micros(150);
/// Maximum consecutive non-yielding burst rounds before yielding to sibling tasks.
const BURST_ROUND_MAX: u16 = 4;
/// Grace period to flush already-queued outbound data when all shard handles drop.
const DISCONNECT_DRAIN_MAX: Duration = Duration::from_secs(1);
/// Upper bound on waiting for queued stream bytes to be ACKed after an explicit
/// `close()` request before the session is forced closed.
const CLOSE_FLUSH_MAX: Duration = Duration::from_secs(5);
/// Minimum interval between unchanged state snapshots published to callers.
const PUB_INTERVAL: Duration = Duration::from_millis(20);

struct SlabTxSink<'a, L: AsyncLink<SlabPage>> {
  pool: &'a LocalSlabPool,
  bucket_li: RefMut<'a, Vec<VecDeque<SlabPage>>>,
  link_li: Ref<'a, Vec<Rc<L>>>,
  bind_li: Ref<'a, Vec<(usize, LinkAddr)>>,
  staged: Option<SlabPage>,
  did_tx: bool,
}

impl<L: AsyncLink<SlabPage>> SlabTxSink<'_, L> {
  #[inline]
  fn link_for(&self, path_id: usize) -> Option<&L> {
    let &(link_idx, _) = self.bind_li.get(path_id)?;
    self.link_li.get(link_idx).map(Rc::as_ref)
  }
}

impl<L: AsyncLink<SlabPage>> TxSink for SlabTxSink<'_, L> {
  #[inline]
  fn acquire(&mut self, path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let headroom = self.link_for(path_id).map_or(0, AsyncLink::tx_headroom);
    let total_cap = headroom.checked_add(cap)?;
    let mut page = self.pool.take_for(total_cap)?;
    page.reserve_head(headroom, cap);
    self.staged = Some(page);
    self.staged.as_mut().map(SlabPage::as_mut_slice)
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    let Some(mut page) = self.staged.take() else {
      return false;
    };
    page.truncate(len);
    let Some(link) = self.link_for(path_id) else {
      self.pool.put(page);
      return false;
    };
    if link.seal_tx_buf(&mut page).is_err() {
      self.pool.put(page);
      return false;
    }
    if self.bucket_li.len() <= path_id {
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

/// Inbound storage: a pooled page for the first async completion, or a frozen
/// `Bytes` slice from the zero-copy batch drain.
pub(crate) enum InBuf {
  Page(SlabPage),
  Bytes(Bytes),
}

/// One inbound datagram (or GRO-coalesced run) waiting for the driver.
pub(crate) struct InPkt {
  link_idx: usize,
  src: LinkAddr,
  gso_seg: u16,
  ecn: u8,
  buf: InBuf,
}

/// Driver-published snapshot for callers outside the reactor thread.
pub(crate) struct ConnView {
  pub state: Cell<u8>,
  pub conv: Cell<u32>,
  pub last_recv_at: Cell<Instant>,
  pub stats: RefCell<SessionStats>,
  /// Per-path snapshots refreshed together with `stats`, reusing one allocation.
  pub path_stat: RefCell<Vec<PathStat>>,
  pub state_notify: Notify,
}

impl ConnView {
  pub fn new() -> Self {
    Self {
      state: Cell::new(0),
      conv: Cell::new(0),
      last_recv_at: Cell::new(Instant::now()),
      stats: RefCell::new(SessionStats::default()),
      path_stat: RefCell::new(Vec::new()),
      state_notify: Notify::new(),
    }
  }

  pub fn publish(&self, session: &MpSession) -> bool {
    self.conv.set(session.conv());
    self.last_recv_at.set(session.last_recv_at());
    let next_state = match session.state() {
      SessionState::Handshaking => 0,
      SessionState::Active => 1,
      SessionState::Closed(_) => 2,
    };
    self.state.set(next_state);
    let stats = session.stats();
    let busy = stats.send_queue > 0 || stats.inflight > 0 || stats.buffered > 0;
    self.stats.replace(stats);
    session.path_stat_into(&mut self.path_stat.borrow_mut());
    if next_state != 0 {
      self.state_notify.notify_waiter_li();
    }
    busy
  }

  pub fn state(&self) -> u8 {
    self.state.get()
  }
}

/// Reactor-owned core: sans-I/O session, links, slab pool, inbox and shard channels.
pub(crate) struct Core<L: AsyncLink<SlabPage>> {
  pub session: RefCell<MpSession>,
  pub inbox: RefCell<Vec<InPkt>>,
  pub pool: LocalSlabPool,
  pub tx_bucket_li: RefCell<Vec<VecDeque<SlabPage>>>,
  /// Paths with a detached TX flush task in flight; their queued pages stay
  /// untouched until that task drains them, preserving per-path ordering.
  pub tx_busy: RefCell<Vec<bool>>,
  pub pending_send: RefCell<VecDeque<(u32, Bytes, bool)>>,
  pub rx_arena: RefCell<BytesMut>,
  pub stop: AbortSource,
  pub disconnected_deadline: Cell<Option<Instant>>,
  pub close_cmd_deadline: Cell<Option<Instant>>,
  pub tx_close_deadline: Cell<Option<Instant>>,
  pub last_pub: Cell<Instant>,
  pub last_pub_state: Cell<u8>,
  pub last_pub_busy: Cell<bool>,
  pub close_tx: RefCell<Option<CloseTx>>,
  pub link_li: RefCell<Vec<Rc<L>>>,
  /// Path id -> `(link_idx, remote)`; mirrored for the transmit pump.
  pub bind_li: RefCell<Vec<(usize, LinkAddr)>>,
  /// Reverse O(1) lookup `(link_idx, remote) -> path_id`.
  pub path_map: RefCell<HashMap<(usize, LinkAddr), usize>>,
  /// Link indexes whose carrier reported a fatal error; never route or expand onto them.
  pub dead_link_li: RefCell<HashSet<usize>>,
  /// Held `Chunk` when `chunk_tx` is temporarily full; retried next round.
  pub pending_chunk: RefCell<Option<Chunk>>,
  pub chunk_tx: super::shard::ChunkTx,
  pub dgram_tx: DgramTx,
  pub cmd_rx: RefCell<Option<CmdRx>>,
  pub local_notify: Notify,
  pub rx_live: Cell<usize>,
  pub rx_done: Notify,
  pub view: Rc<ConnView>,
}

impl<L: AsyncLink<SlabPage> + 'static> Core<L> {
  fn find_path(&self, link_idx: usize, remote: LinkAddr) -> Option<usize> {
    self.path_map.borrow().get(&(link_idx, remote)).copied()
  }

  /// Marks every session path riding a dead carrier as lost.
  fn mark_link_paths_lost(&self, link_idx: usize) {
    self.dead_link_li.borrow_mut().insert(link_idx);
    let path_id_li: Vec<usize> = self
      .bind_li
      .borrow()
      .iter()
      .enumerate()
      .filter_map(|(path_id, &(idx, _))| (idx == link_idx).then_some(path_id))
      .collect();
    if path_id_li.is_empty() {
      return;
    }
    {
      let mut bind_li = self.bind_li.borrow_mut();
      for &path_id in &path_id_li {
        if let Some(entry) = bind_li.get_mut(path_id) {
          *entry = (usize::MAX, entry.1);
        }
      }
    }
    self
      .path_map
      .borrow_mut()
      .retain(|&(idx, _), _| idx != link_idx);
    {
      let mut buckets = self.tx_bucket_li.borrow_mut();
      for &path_id in &path_id_li {
        if let Some(bucket) = buckets.get_mut(path_id) {
          for page in bucket.drain(..) {
            self.pool.put(page);
          }
        }
      }
    }
    let now = Instant::now();
    let mut session = self.session.borrow_mut();
    for path_id in path_id_li {
      session.on_path_lost(path_id, now);
    }
    self.local_notify.notify_one();
  }

  fn register_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) -> Option<usize> {
    if self.dead_link_li.borrow().contains(&link_idx) {
      return None;
    }
    let idx16 = u16::try_from(link_idx).ok()?;
    let (caps, mtu) = self
      .link_li
      .borrow()
      .get(link_idx)
      .map_or((LinkCaps::NONE, 0), |l| {
        let meta = l.meta();
        (meta.caps, meta.mtu)
      });
    let path_id = self
      .session
      .borrow_mut()
      .add_path_with_meta(idx16, remote, caps, mtu, now)
      .ok()?;
    let mut bind_li = self.bind_li.borrow_mut();
    if path_id == bind_li.len() {
      bind_li.push((link_idx, remote));
    }
    self
      .path_map
      .borrow_mut()
      .insert((link_idx, remote), path_id);
    Some(path_id)
  }

  /// Path id for `(link_idx, src)`; validates header/conv before path creation
  /// and migrates NAT-rebound peers in place.
  fn route(&self, link_idx: usize, src: LinkAddr, data: &[u8], now: Instant) -> Option<usize> {
    if self.dead_link_li.borrow().contains(&link_idx) {
      return None;
    }
    if let Some(path_id) = self.find_path(link_idx, src) {
      return Some(path_id);
    }
    let header = Header::decode_slice(data).ok()?;
    let (role, session_state, conv, known_peer, path_cnt, path_max) = {
      let session = self.session.borrow();
      (
        session.role(),
        session.state(),
        session.conv(),
        session.is_known_peer(src),
        session.path_li_len(),
        session.path_max(),
      )
    };
    let header_ok = match session_state {
      SessionState::Closed(_) => false,
      SessionState::Handshaking => role == Role::Server && header.kind == PacketKind::Hello,
      SessionState::Active => {
        (role == Role::Server && header.kind == PacketKind::Hello) || header.conv_id == conv
      }
    };
    if !header_ok {
      return None;
    }
    if matches!(session_state, SessionState::Active) && !known_peer && header.conv_id == conv {
      let matched = self
        .session
        .borrow()
        .find_rebind_path(link_idx, src, header.path_slot);
      if let Some((old_id, old_remote)) = matched {
        if let Some(entry) = self.bind_li.borrow_mut().get_mut(old_id) {
          *entry = (link_idx, src);
        }
        {
          let mut map = self.path_map.borrow_mut();
          map.remove(&(link_idx, old_remote));
          map.insert((link_idx, src), old_id);
        }
        self.session.borrow_mut().rebind_path(old_id, src, now);
        return Some(old_id);
      }
    }
    if path_cnt >= path_max || (role != Role::Server && !known_peer) {
      return None;
    }
    self.register_path(link_idx, src, now)
  }

  fn try_add_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) {
    if self.find_path(link_idx, remote).is_some() {
      return;
    }
    let _ = self.register_path(link_idx, remote, now);
  }

  /// Expands to peer-advertised ports after establishment.
  fn expand(&self, now: Instant) {
    let base = self.bind_li.borrow().first().map(|(_, remote)| *remote);
    let Some(base) = base else {
      return;
    };
    let link_cnt = self.link_li.borrow().len();
    let pair_li = self
      .session
      .borrow_mut()
      .plan_peer_port_expansion(base, link_cnt);
    let dead = self.dead_link_li.borrow();
    for (link_idx, remote) in pair_li {
      if dead.contains(&link_idx) {
        continue;
      }
      self.try_add_path(link_idx, remote, now);
    }
  }

  fn enqueue_send(&self, stream: u32, data: Bytes, fin: bool) -> StdResult<(), (Error, Bytes)> {
    let mut session = self.session.borrow_mut();
    session.queue_send_or_return(stream, data)?;
    if fin {
      let _ = session.finish_stream(stream);
    }
    Ok(())
  }

  /// Drains pending backpressured sends first, then worker commands.
  fn apply_cmd_li(&self, now: Instant) {
    let mut pending = mem::take(&mut *self.pending_send.borrow_mut());
    while let Some((stream, data, fin)) = pending.pop_front() {
      if let Err((Error::WindowFull, returned)) = self.enqueue_send(stream, data, fin) {
        pending.push_front((stream, returned, fin));
        *self.pending_send.borrow_mut() = pending;
        return;
      }
    }
    if self.disconnected_deadline.get().is_some() {
      return;
    }
    let rx_borrow = self.cmd_rx.borrow();
    let Some(cmd_rx) = rx_borrow.as_ref() else {
      return;
    };
    loop {
      match cmd_rx.try_recv() {
        Ok(ShardCmd::Send { stream, data, fin }) => {
          if let Err((Error::WindowFull, returned)) = self.enqueue_send(stream, data, fin) {
            self
              .pending_send
              .borrow_mut()
              .push_back((stream, returned, fin));
            return;
          }
        }
        Ok(ShardCmd::SendDgram(data)) => {
          let _ = self.session.borrow_mut().queue_datagram(data);
        }
        Ok(ShardCmd::SetClass { stream, class }) => {
          let _ = self.session.borrow_mut().set_stream_class(stream, class);
        }
        Ok(ShardCmd::SwitchCc(mode)) => {
          self.session.borrow_mut().set_congestion_mode(mode, now);
        }
        Ok(ShardCmd::Open {
          class,
          ordered,
          reply,
        }) => {
          let id = self.session.borrow_mut().open_stream(class, ordered);
          let _ = reply.send(id);
        }
        Ok(ShardCmd::Close) => {
          if self.close_cmd_deadline.get().is_none() {
            self.close_cmd_deadline.set(Some(now + CLOSE_FLUSH_MAX));
          }
        }
        Err(TryRecvErr::Empty) => return,
        Err(TryRecvErr::Closed) => {
          if self.disconnected_deadline.get().is_none() {
            self
              .disconnected_deadline
              .set(Some(now + DISCONNECT_DRAIN_MAX));
          }
          return;
        }
      }
    }
  }

  /// Delivers one single-datagram slice (or split GRO segment) into `session`.
  fn deliver_datagram(&self, path_id: usize, slice: &[u8], ecn: u8, now: Instant) {
    let accepted = if slice.len() >= 2 && slice[1] == PacketKind::Data.to_u8() {
      let raw = {
        let mut arena = self.rx_arena.borrow_mut();
        if arena.capacity() < slice.len() {
          *arena = BytesMut::with_capacity(RX_ARENA_CAP.max(slice.len()));
        }
        arena.extend_from_slice(slice);
        arena.split().freeze()
      };
      self
        .session
        .borrow_mut()
        .on_datagram_bytes(path_id, raw, now)
    } else {
      self.session.borrow_mut().on_datagram(path_id, slice, now)
    };
    if let Ok(n) = accepted
      && n > 0
      && (ecn & 0x03) == 0x03
    {
      self.session.borrow_mut().on_ecn_ce(path_id, now);
    }
  }

  /// Delivers a frozen batch-drain packet without copying its Data payload.
  fn deliver_owned(&self, path_id: usize, raw: Bytes, ecn: u8, now: Instant) {
    let accepted = self
      .session
      .borrow_mut()
      .on_datagram_bytes(path_id, raw, now);
    if let Ok(n) = accepted
      && n > 0
      && (ecn & 0x03) == 0x03
    {
      self.session.borrow_mut().on_ecn_ce(path_id, now);
    }
  }

  /// Feeds inbound datagrams (including kernel `UDP_GRO` coalesced batches)
  /// into the session and returns slab pages to the pool.
  fn drain_inbox(&self, now: Instant) {
    let mut inbox = mem::take(&mut *self.inbox.borrow_mut());
    for pkt in inbox.drain(..) {
      match pkt.buf {
        InBuf::Page(page) => {
          let slice = page.as_slice();
          let seg_len = usize::from(pkt.gso_seg);
          if seg_len > 0 && slice.len() > seg_len {
            for seg in slice.chunks(seg_len) {
              if let Some(path_id) = self.route(pkt.link_idx, pkt.src, seg, now) {
                self.deliver_datagram(path_id, seg, pkt.ecn, now);
              }
            }
          } else if let Some(path_id) = self.route(pkt.link_idx, pkt.src, slice, now) {
            self.deliver_datagram(path_id, slice, pkt.ecn, now);
          }
          self.pool.put(page);
        }
        InBuf::Bytes(mut bytes) => {
          let seg_len = usize::from(pkt.gso_seg);
          while !bytes.is_empty() {
            let take = if seg_len > 0 {
              seg_len.min(bytes.len())
            } else {
              bytes.len()
            };
            let seg = bytes.split_to(take);
            if let Some(path_id) = self.route(pkt.link_idx, pkt.src, &seg, now) {
              self.deliver_owned(path_id, seg, pkt.ecn, now);
            }
            if seg_len == 0 {
              break;
            }
          }
        }
      }
    }
    let mut cur = self.inbox.borrow_mut();
    if cur.is_empty() {
      *cur = inbox;
    }
  }

  /// Hands delivered chunks to the bounded shard channel without dropping on
  /// backpressure.
  fn deliver_chunk_li(&self) {
    loop {
      let item = {
        let mut pending = self.pending_chunk.borrow_mut();
        if let Some(c) = pending.take() {
          c
        } else {
          let Some(c) = self.session.borrow_mut().poll_chunk() else {
            return;
          };
          c
        }
      };
      if let Err(err) = self.chunk_tx.try_send(item) {
        if let TrySendErr::Full(returned) = err {
          *self.pending_chunk.borrow_mut() = Some(returned);
        }
        return;
      }
    }
  }

  /// Starts one detached flush task per blocked path so a slow TCP stream or a
  /// full UDP queue never freezes the shared driver round.
  fn dispatch_tx(&self, core: &Rc<Self>) {
    let path_cnt = self
      .bind_li
      .borrow()
      .len()
      .min(self.tx_bucket_li.borrow().len());
    {
      let mut busy = self.tx_busy.borrow_mut();
      if busy.len() < path_cnt {
        busy.resize(path_cnt, false);
      }
    }
    for want_reliable in [false, true] {
      for path_id in 0..path_cnt {
        if self.tx_bucket_li.borrow()[path_id].is_empty()
          || self.tx_busy.borrow().get(path_id).copied().unwrap_or(false)
        {
          continue;
        }
        let target = self
          .bind_li
          .borrow()
          .get(path_id)
          .copied()
          .and_then(|(link_idx, remote)| {
            self
              .link_li
              .borrow()
              .get(link_idx)
              .cloned()
              .map(|link| (link, remote))
          });
        let Some((link, remote)) = target else {
          for page in self.tx_bucket_li.borrow_mut()[path_id].drain(..) {
            self.pool.put(page);
          }
          continue;
        };
        let is_reliable = link.meta().caps.contains(LinkCaps::RELIABLE_STREAM);
        if is_reliable != want_reliable {
          continue;
        }
        let progress = {
          let mut bucket_li = self.tx_bucket_li.borrow_mut();
          flush_queue_sync(
            link.as_ref(),
            remote,
            &self.pool,
            &mut bucket_li[path_id],
            |payload_len| {
              self
                .session
                .borrow_mut()
                .on_path_emsgsize(path_id, payload_len, Instant::now());
              self.local_notify.notify_one();
            },
          )
        };
        match progress {
          TxProgress::Drained => {}
          TxProgress::Fatal => {
            for page in self.tx_bucket_li.borrow_mut()[path_id].drain(..) {
              self.pool.put(page);
            }
            self
              .session
              .borrow_mut()
              .on_path_lost(path_id, Instant::now());
            self.local_notify.notify_one();
          }
          TxProgress::Blocked => Self::spawn_tx_flush(core, path_id, link, remote),
        }
      }
    }
  }

  /// Moves queued pages of `path_id` into a detached TX task; pages emitted
  /// while it runs are appended to the same bucket and picked up in order.
  fn spawn_tx_flush(core: &Rc<Self>, path_id: usize, link: Rc<L>, remote: LinkAddr) {
    {
      let mut busy = core.tx_busy.borrow_mut();
      if busy.len() <= path_id {
        busy.resize(path_id + 1, false);
      }
      if busy[path_id] {
        return;
      }
      busy[path_id] = true;
    }
    let core = Rc::clone(core);
    spawn_local(async move {
      loop {
        let mut queue = {
          let mut bucket_li = core.tx_bucket_li.borrow_mut();
          bucket_li
            .get_mut(path_id)
            .map(mem::take)
            .unwrap_or_default()
        };
        if queue.is_empty() {
          break;
        }
        let flush_fut = flush_queue_async(
          link.as_ref(),
          remote,
          &core.pool,
          &mut queue,
          |payload_len| {
            core
              .session
              .borrow_mut()
              .on_path_emsgsize(path_id, payload_len, Instant::now());
            core.local_notify.notify_one();
          },
        );
        match select(core.stop.aborted(), flush_fut).await {
          Either::Left(()) => {
            for page in queue.drain(..) {
              core.pool.put(page);
            }
            break;
          }
          Either::Right(true) => {
            for page in queue.drain(..) {
              core.pool.put(page);
            }
            core
              .session
              .borrow_mut()
              .on_path_lost(path_id, Instant::now());
            core.local_notify.notify_one();
            break;
          }
          Either::Right(false) => {}
        }
      }
      core.tx_busy.borrow_mut()[path_id] = false;
      core.local_notify.notify_one();
    })
    .detach();
  }

  /// Forwards delivered unreliable datagrams without blocking the driver.
  fn deliver_dgram_li(&self) {
    loop {
      let Some(dgram) = self.session.borrow_mut().poll_datagram() else {
        return;
      };
      if self.dgram_tx.try_send(dgram).is_err() {
        return;
      }
    }
  }

  /// One driver round; returns `(alive, emitted_any)`.
  fn drive(&self, core: &Rc<Self>, now: Instant) -> (bool, bool) {
    // Process incoming ACKs/window updates first to free send window before pumping commands.
    self.drain_inbox(now);
    self.apply_cmd_li(now);
    self.expand(now);
    self.deliver_dgram_li();
    self.deliver_chunk_li();
    // Close only after queued writes flush/ack or once a grace window expires:
    // the caller asked for `close()`, or every shard handle was dropped.
    let close_ready = {
      let session = self.session.borrow();
      if session.is_closed() {
        false
      } else {
        let pending_empty = self.pending_send.borrow().is_empty();
        self
          .close_cmd_deadline
          .get()
          .is_some_and(|dl| close_due(&session, pending_empty, now, dl))
          || self
            .disconnected_deadline
            .get()
            .is_some_and(|dl| close_due(&session, pending_empty, now, dl))
      }
    };
    if close_ready {
      self.session.borrow_mut().close(CloseReason::Normal, now);
    }
    // Encode datagrams directly into `tx_bucket_li` pooled slab pages via `TxSink`.
    let did_tx = {
      let mut sink = SlabTxSink {
        pool: &self.pool,
        bucket_li: self.tx_bucket_li.borrow_mut(),
        link_li: self.link_li.borrow(),
        bind_li: self.bind_li.borrow(),
        staged: None,
        did_tx: false,
      };
      self.session.borrow_mut().poll_transmit_into(now, &mut sink);
      sink.did_tx
    };
    if did_tx {
      self.dispatch_tx(core);
    }
    {
      let session = self.session.borrow();
      let state_tag = match session.state() {
        SessionState::Handshaking => 0u8,
        SessionState::Active => 1u8,
        SessionState::Closed(_) => 2u8,
      };
      let pending_empty = self.pending_send.borrow().is_empty();
      let drained_to_idle = self.last_pub_busy.get() && tx_drained(&session, pending_empty);
      if state_tag != self.last_pub_state.get()
        || drained_to_idle
        || now.saturating_duration_since(self.last_pub.get()) >= PUB_INTERVAL
      {
        self.last_pub_state.set(state_tag);
        self.last_pub.set(now);
        self.last_pub_busy.set(self.view.publish(&session));
      }
    }
    // Wait up to `DISCONNECT_DRAIN_MAX` for detached TX tasks, then abort any dead links
    // so `close().await` cannot wedge forever on a half-open carrier.
    let tx_idle = self.tx_busy.borrow().iter().all(|busy| !*busy)
      && self.tx_bucket_li.borrow().iter().all(VecDeque::is_empty);
    let closed_ready = {
      let session = self.session.borrow();
      let session_closed = session.is_closed() && !session.close_pending();
      if !session_closed {
        self.tx_close_deadline.set(None);
        false
      } else if tx_idle {
        true
      } else {
        let limit = match self.tx_close_deadline.get() {
          Some(dl) => dl,
          None => {
            let dl = now + DISCONNECT_DRAIN_MAX;
            self.tx_close_deadline.set(Some(dl));
            dl
          }
        };
        now >= limit
      }
    };
    (!closed_ready, did_tx)
  }
}

/// Hot-adds a newly punched link to a live reactor core and spawns its RX task.
pub(crate) fn add_punched_path<L: AsyncLink<SlabPage> + 'static>(
  core: &Rc<Core<L>>,
  path: PunchedPath<L>,
) -> StdResult<usize, Error> {
  if core.stop.is_aborted() {
    return Err(Error::Closed(CloseReason::Normal));
  }
  {
    let session = core.session.borrow();
    if session.path_li_len() >= session.path_max() {
      return Err(Error::NoPath);
    }
  }
  let link_idx = core.link_li.borrow().len();
  let idx16 = u16::try_from(link_idx).map_err(|_| Error::NoPath)?;
  let meta = path.link.meta();
  let caps = meta.caps;
  let mtu = meta.mtu;
  let now = Instant::now();
  let path_id = {
    let mut session = core.session.borrow_mut();
    session.register_peer_addr(path.remote);
    session.add_path_with_meta(idx16, path.remote, caps, mtu, now)?
  };
  core.link_li.borrow_mut().push(Rc::new(path.link));
  {
    let mut bind_li = core.bind_li.borrow_mut();
    if path_id == bind_li.len() {
      bind_li.push((link_idx, path.remote));
    }
  }
  core
    .path_map
    .borrow_mut()
    .insert((link_idx, path.remote), path_id);
  spawn_rx_task(Rc::clone(core), link_idx);
  core.local_notify.notify_waiter_li();
  Ok(path_id)
}

struct RxTaskGuard<L: AsyncLink<SlabPage>>(Rc<Core<L>>);

impl<L: AsyncLink<SlabPage>> Drop for RxTaskGuard<L> {
  fn drop(&mut self) {
    let left = self.0.rx_live.get().saturating_sub(1);
    self.0.rx_live.set(left);
    if left == 0 {
      self.0.rx_done.notify_waiter_li();
    }
  }
}

/// Spawns one RX loop task for `core.link_li[link_idx]` on the current `qio` runtime.
pub(crate) fn spawn_rx_task<L: AsyncLink<SlabPage> + 'static>(core: Rc<Core<L>>, link_idx: usize) {
  core.rx_live.set(core.rx_live.get() + 1);
  spawn_local(async move {
    let _rx_guard = RxTaskGuard(Rc::clone(&core));
    let Some(link) = core.link_li.borrow().get(link_idx).cloned() else {
      return;
    };
    let mut rx_buf = RxDrainBuf::new(link.meta(), 0);
    let mut bytes_buf = BytesRxDrainBuf::new(link.meta(), 0);
    let is_reliable = link.meta().caps.contains(LinkCaps::RELIABLE_STREAM);
    let mut bytes_ok = link.meta().caps.contains(LinkCaps::BATCH_RECV);
    let mut first_page = BytesMut::with_capacity(bytes_buf.page_cap());
    loop {
      if bytes_ok {
        let mut should_notify = false;
        match bytes_buf.drain_after_first(link.as_ref(), |bytes, extra_meta| {
          let mut inbox = core.inbox.borrow_mut();
          should_notify |= inbox.is_empty();
          inbox.push(InPkt {
            link_idx,
            src: extra_meta.src,
            gso_seg: extra_meta.gso_seg,
            ecn: extra_meta.ecn,
            buf: InBuf::Bytes(bytes.freeze()),
          });
        }) {
          Some(n) if n > 0 => {
            if should_notify {
              core.local_notify.notify_one();
            }
            if core.stop.is_aborted() {
              break;
            }
            continue;
          }
          Some(_) => {}
          None => bytes_ok = false,
        }
      }
      if bytes_ok {
        if first_page.capacity() < bytes_buf.recv_cap() {
          first_page = BytesMut::with_capacity(bytes_buf.page_cap());
        }
        let buf = mem::take(&mut first_page);
        let Either::Right((res, buf)) =
          select(core.stop.aborted(), link.recv_meta_bytes(buf)).await
        else {
          break;
        };
        match res {
          Ok(RxMeta {
            len,
            src,
            gso_seg,
            ecn,
          }) => {
            let mut buf = buf;
            let packet = buf.split_to(len.min(buf.len()));
            first_page = buf;
            let mut should_notify = {
              let mut inbox = core.inbox.borrow_mut();
              let was_empty = inbox.is_empty();
              inbox.push(InPkt {
                link_idx,
                src,
                gso_seg,
                ecn,
                buf: InBuf::Bytes(packet.freeze()),
              });
              was_empty
            };
            match bytes_buf.drain_after_first(link.as_ref(), |bytes, extra_meta| {
              let mut inbox = core.inbox.borrow_mut();
              should_notify |= inbox.is_empty();
              inbox.push(InPkt {
                link_idx,
                src: extra_meta.src,
                gso_seg: extra_meta.gso_seg,
                ecn: extra_meta.ecn,
                buf: InBuf::Bytes(bytes.freeze()),
              });
            }) {
              Some(_) => {}
              None => bytes_ok = false,
            }
            if should_notify {
              core.local_notify.notify_one();
            }
            continue;
          }
          Err(LinkError::Unsupported) => {
            first_page = buf;
            bytes_ok = false;
          }
          Err(err) => {
            first_page = buf;
            if core.stop.is_aborted() || is_fatal_rx_err(&err, is_reliable) {
              core.mark_link_paths_lost(link_idx);
              break;
            }
            let retry_now = matches!(
              err,
              LinkError::Io(ref io_err)
                if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
            );
            if !retry_now {
              sleep(Duration::from_millis(1)).await;
            }
            continue;
          }
        }
      }
      let page = rx_buf.alloc_page(&core.pool);
      let Either::Right((res, mut page)) =
        select(core.stop.aborted(), link.recv_meta_from(page)).await
      else {
        break;
      };
      let RxMeta {
        len,
        src,
        gso_seg,
        ecn,
      } = match res {
        Ok(meta) => meta,
        Err(err) => {
          core.pool.put(page);
          if core.stop.is_aborted() || is_fatal_rx_err(&err, is_reliable) {
            core.mark_link_paths_lost(link_idx);
            break;
          }
          let retry_now = matches!(
            err,
            LinkError::Io(ref io_err)
              if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
          );
          if !retry_now {
            sleep(Duration::from_millis(1)).await;
          }
          continue;
        }
      };
      page.truncate(len);
      let mut should_notify = {
        let mut inbox = core.inbox.borrow_mut();
        let was_empty = inbox.is_empty();
        inbox.push(InPkt {
          link_idx,
          src,
          gso_seg,
          ecn,
          buf: InBuf::Page(page),
        });
        was_empty
      };
      if bytes_ok {
        let drained = bytes_buf.drain_after_first(link.as_ref(), |bytes, extra_meta| {
          let mut inbox = core.inbox.borrow_mut();
          should_notify |= inbox.is_empty();
          inbox.push(InPkt {
            link_idx,
            src: extra_meta.src,
            gso_seg: extra_meta.gso_seg,
            ecn: extra_meta.ecn,
            buf: InBuf::Bytes(bytes.freeze()),
          });
        });
        if drained.is_none() {
          bytes_ok = false;
        }
      }
      if !bytes_ok {
        rx_buf.drain_after_first(link.as_ref(), &core.pool, |extra_page, extra_meta| {
          let mut inbox = core.inbox.borrow_mut();
          should_notify |= inbox.is_empty();
          inbox.push(InPkt {
            link_idx,
            src: extra_meta.src,
            gso_seg: extra_meta.gso_seg,
            ecn: extra_meta.ecn,
            buf: InBuf::Page(extra_page),
          });
        });
      }
      if should_notify {
        core.local_notify.notify_one();
      }
    }
  })
  .detach();
}

/// Spawns N RX tasks plus the exact-deadline pacing driver on the current `qio` runtime.
pub(crate) fn spawn_task_li<L: AsyncLink<SlabPage> + 'static>(core: Rc<Core<L>>, sig_rx: SigRx) {
  let link_cnt = core.link_li.borrow().len();
  for link_idx in 0..link_cnt {
    spawn_rx_task(Rc::clone(&core), link_idx);
  }
  spawn_local(async move {
    let mut burst_round = 0u16;
    let mut sig_closed = false;
    let mut now = Instant::now();
    loop {
      if !sig_closed {
        loop {
          match sig_rx.try_recv() {
            Ok(_) => {}
            Err(TryRecvErr::Empty) => break,
            Err(TryRecvErr::Closed) => {
              sig_closed = true;
              break;
            }
          }
        }
      }
      let (alive, did_tx) = core.drive(&core, now);
      if !alive {
        core.stop.abort();
        core.link_li.borrow_mut().clear();
        if let Some(rx) = core.cmd_rx.borrow_mut().take() {
          while rx.try_recv().is_ok() {}
          drop(rx);
        }
        let _ = timeout_at(Instant::now() + DISCONNECT_DRAIN_MAX, async {
          while core.rx_live.get() > 0 {
            core.rx_done.notified().await;
          }
        })
        .await;
        // Flush queued async-cancel CQEs so the reactor closes orphaned socket
        // descriptors before callers rebind the same local addresses.
        sleep(Duration::from_micros(200)).await;
        let _ = core.close_tx.borrow_mut().take();
        break;
      }
      if !core.inbox.borrow().is_empty() {
        burst_round += 1;
        if burst_round >= BURST_ROUND_MAX {
          burst_round = 0;
          yield_now().await;
        }
        now = Instant::now();
        continue;
      }
      if did_tx {
        now = Instant::now();
      }
      if core.pending_chunk.borrow().is_some() && !core.chunk_tx.is_full() {
        core.deliver_chunk_li();
      }
      let deadline = {
        let session = core.session.borrow();
        let mut dl = session.next_timer(now);
        if !session.is_closed()
          && let Some(dis) = core.disconnected_deadline.get()
        {
          dl = Some(dl.map_or(dis, |cur| cur.min(dis)));
        }
        if let Some(close_dl) = core.tx_close_deadline.get() {
          dl = Some(dl.map_or(close_dl, |cur| cur.min(close_dl)));
        }
        if core.pending_chunk.borrow().is_some() && !core.chunk_tx.is_full() {
          let retry = now + SPIN_FLOOR;
          dl = Some(dl.map_or(retry, |cur| cur.min(retry)));
        }
        dl
      };
      if deadline.is_some_and(|dl| dl <= now) && did_tx {
        burst_round = 0;
        yield_now().await;
        now = Instant::now();
        continue;
      }
      let before = now;
      if let Some(dl) = deadline {
        let effective = dl.max(now + SPIN_FLOOR);
        if sig_closed {
          let _ = timeout_at(effective, core.local_notify.notified()).await;
        } else if let Ok(Either::Right(Err(_))) = timeout_at(
          effective,
          select(core.local_notify.notified(), sig_rx.recv()),
        )
        .await
        {
          sig_closed = true;
        }
      } else if sig_closed {
        core.local_notify.notified().await;
      } else if matches!(
        select(core.local_notify.notified(), sig_rx.recv()).await,
        Either::Right(Err(_))
      ) {
        sig_closed = true;
      }
      let after = Instant::now();
      if after.saturating_duration_since(before) < Duration::from_micros(50) {
        burst_round += 1;
        if burst_round >= BURST_ROUND_MAX {
          burst_round = 0;
          yield_now().await;
          now = Instant::now();
          continue;
        }
      } else {
        burst_round = 0;
      }
      now = after;
    }
  })
  .detach();
}
