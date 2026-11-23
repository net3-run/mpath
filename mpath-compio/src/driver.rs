use std::{
  array,
  cell::{Cell, RefCell},
  collections::VecDeque,
  future::Future,
  io::ErrorKind,
  mem,
  pin::{Pin, pin},
  rc::Rc,
  sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
  },
  task::{Context, Poll, Waker},
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use compio::{
  runtime::spawn,
  time::{sleep, timeout_at},
};
use crossfire::{TryRecvError, TrySendError, oneshot::TxOneshot};
#[cfg(unix)]
use libc::EBADF;
use mpath_core::{
  Chunk, Error, MpSession, Result, Role, SessionState, SessionStats,
  wire::{CloseReason, PacketKind},
};
use mpath_link::{AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkKind};

use super::{
  shard::{CmdRx, ShardCmd, SigRx, SigTx},
  slab::{LocalSlabPool, SlabPage},
};

/// Reactor tick cap so command channels stay responsive without busy spin.
const TICK_MAX: Duration = Duration::from_millis(50);
/// Sleep floor when `next_timer` sits in the past yet nothing could be emitted.
const SPIN_FLOOR: Duration = Duration::from_millis(1);
/// Maximum consecutive non-yielding burst rounds before yielding to sibling tasks.
const BURST_ROUND_MAX: u16 = 4;
/// Pages preallocated per reactor `LocalSlabPool`.
pub(super) const SLAB_PREALLOC: usize = 64;
/// Contiguous arena chunk capacity for zero-copy inbound `PacketKind::Data` slicing.
pub(super) const RX_ARENA_CAP: usize = 32 * 1024;
/// Max non-blocking UDP datagrams drained per RX completion wakeup.
const RX_DRAIN_MAX: usize = 31;
/// Batch size for non-blocking `recvmmsg` / `sendmmsg` calls.
const RX_MMSG_BATCH: usize = 16;
const TX_MMSG_BATCH: usize = 16;
/// Max UDP segments packed into a single Linux `UDP_SEGMENT` GSO send.
const GSO_SEG_MAX: usize = 8;
/// Total payload ceiling per GSO batch.
const GSO_BYTE_MAX: usize = 11_200;
/// Minimum datagram payload eligible for GSO coalescing.
const GSO_SEG_MIN: usize = 64;
/// Grace period to flush already-queued outbound data when all shard handles drop.
const DISCONNECT_DRAIN_MAX: Duration = Duration::from_secs(1);
/// Minimum interval between unchanged state snapshots published to callers.
const PUB_INTERVAL: Duration = Duration::from_millis(20);
/// Interval and idle page retention budget for periodic slab pool shrinking.
const SHRINK_INTERVAL: Duration = Duration::from_secs(5);
const SHRINK_KEEP: usize = 256;

/// True only when a socket error means the link/fd is permanently dead;
/// transient ICMP errors (`ECONNREFUSED`, `EMSGSIZE`, `EHOSTUNREACH`,
/// `EAGAIN`, `EINTR`) must never tear down an RX loop.
fn is_fatal_rx_err(err: &LinkError) -> bool {
  match err {
    LinkError::Closed => true,
    LinkError::Io(io_err) => {
      #[cfg(unix)]
      let bad_fd = io_err.raw_os_error() == Some(EBADF);
      #[cfg(not(unix))]
      let bad_fd = false;
      io_err.kind() == ErrorKind::BrokenPipe || bad_fd
    }
    _ => false,
  }
}

fn is_fatal_tx_err(err: &LinkError) -> bool {
  matches!(
    err,
    LinkError::Closed
      | LinkError::Unsupported
      | LinkError::Addr
      | LinkError::SegLen
      | LinkError::MsgTooLarge { .. }
      | LinkError::Config
  )
}

/// Yields once to the single-threaded compio scheduler so RX and timer tasks
/// cannot starve behind a continuously ready driver loop.
async fn yield_once() {
  struct YieldOnce(bool);
  impl Future for YieldOnce {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
      if self.0 {
        Poll::Ready(())
      } else {
        self.0 = true;
        cx.waker().wake_by_ref();
        Poll::Pending
      }
    }
  }
  YieldOnce(false).await;
}

/// One inbound datagram waiting for the driver.
pub(crate) struct InPkt {
  link_idx: usize,
  src: LinkAddr,
  page: SlabPage,
}

/// Driver-published snapshot for callers outside the reactor thread.
pub(crate) struct ConnView {
  pub state: Cell<u8>,
  pub conv: Cell<u32>,
  pub stats: RefCell<SessionStats>,
  /// Latest aggregate wire throughput estimate shared with the shard handle.
  wire_rate_bps: Arc<AtomicU64>,
  waker_li: RefCell<Vec<Waker>>,
}

impl ConnView {
  pub fn new() -> Self {
    Self {
      state: Cell::new(0),
      conv: Cell::new(0),
      stats: RefCell::new(SessionStats::default()),
      wire_rate_bps: Arc::new(AtomicU64::new(0)),
      waker_li: RefCell::new(Vec::new()),
    }
  }

  /// Shared throughput slot handed to the cross-core shard handle.
  pub fn wire_rate_arc(&self) -> Arc<AtomicU64> {
    Arc::clone(&self.wire_rate_bps)
  }

  pub fn register_waiter(&self, waker: &Waker) {
    let mut waker_li = self.waker_li.borrow_mut();
    if !waker_li.iter().any(|w| w.will_wake(waker)) {
      waker_li.push(waker.clone());
    }
  }

  pub fn publish(&self, session: &MpSession) {
    self.conv.set(session.conv());
    let next_state = match session.state() {
      SessionState::Handshaking => 0,
      SessionState::Active => 1,
      SessionState::Closed(_) => 2,
    };
    self.state.set(next_state);
    let st = session.stats();
    // Prefer the measured delivery rate; fall back to half the pacing target
    // before the first delivery sample exists.
    let rate_bps = if st.delivery_rate_bps > 0 {
      st.delivery_rate_bps
    } else {
      st.pacing_rate_bps / 2
    };
    self.wire_rate_bps.store(rate_bps, Ordering::Relaxed);
    self.stats.replace(st);
    if next_state != 0 {
      for waker in self.waker_li.borrow_mut().drain(..) {
        waker.wake();
      }
    }
  }

  pub fn state(&self) -> u8 {
    self.state.get()
  }
}

/// Single-threaded shutdown broadcast waking blocked RX futures on `!alive`.
pub(crate) struct StopSignal {
  stopped: Cell<bool>,
  waker_li: RefCell<Vec<Waker>>,
}

impl StopSignal {
  pub(crate) fn new() -> Self {
    Self {
      stopped: Cell::new(false),
      waker_li: RefCell::new(Vec::new()),
    }
  }

  fn is_stopped(&self) -> bool {
    self.stopped.get()
  }

  fn register(&self, waker: &Waker) {
    let mut waker_li = self.waker_li.borrow_mut();
    if !waker_li.iter().any(|w| w.will_wake(waker)) {
      waker_li.push(waker.clone());
    }
  }

  pub(crate) fn trigger(&self) {
    self.stopped.set(true);
    let mut waker_li = self.waker_li.borrow_mut();
    for waker in waker_li.drain(..) {
      waker.wake();
    }
  }
}

struct OrStop<'a, F> {
  stop: &'a StopSignal,
  fut: Pin<&'a mut F>,
}

impl<F: Future> Future for OrStop<'_, F> {
  type Output = Option<F::Output>;

  fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
    let me = self.get_mut();
    if me.stop.is_stopped() {
      return Poll::Ready(None);
    }
    if let Poll::Ready(out) = me.fut.as_mut().poll(cx) {
      return Poll::Ready(Some(out));
    }
    me.stop.register(cx.waker());
    if me.stop.is_stopped() {
      Poll::Ready(None)
    } else {
      Poll::Pending
    }
  }
}

/// Reactor-owned core: sans-I/O session, links, slab pool, inbox and shard channels.
pub(crate) struct Core<L: AsyncLink<SlabPage>> {
  pub session: RefCell<MpSession>,
  pub inbox: RefCell<Vec<InPkt>>,
  pub pool: RefCell<LocalSlabPool>,
  pub tx_bucket_li: RefCell<Vec<VecDeque<SlabPage>>>,
  pub pending_send: RefCell<VecDeque<(u32, Bytes, bool)>>,
  pub rx_arena: RefCell<BytesMut>,
  pub stop: StopSignal,
  pub disconnected_deadline: Cell<Option<Instant>>,
  pub last_pub: Cell<Instant>,
  pub last_pub_state: Cell<u8>,
  pub last_shrink: Cell<Instant>,
  pub close_waiter_li: RefCell<Vec<TxOneshot<()>>>,
  pub link_li: Vec<L>,
  /// Path id -> `(link_idx, remote)`; mirrored for the transmit pump.
  pub bind_li: RefCell<Vec<(usize, LinkAddr)>>,
  /// Held chunk when `chunk_tx` is temporarily full; retried next round.
  pub pending_chunk: RefCell<Option<Chunk>>,
  pub chunk_tx: super::shard::ChunkTx,
  pub cmd_rx: CmdRx,
  pub sig_tx: SigTx,
  pub view: Rc<ConnView>,
}

impl<L: AsyncLink<SlabPage>> Core<L> {
  fn find_path(&self, link_idx: usize, remote: LinkAddr) -> Option<usize> {
    self
      .bind_li
      .borrow()
      .iter()
      .position(|(idx, r)| *idx == link_idx && *r == remote)
  }

  fn register_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) -> Option<usize> {
    let idx16 = u16::try_from(link_idx).ok()?;
    let caps = self
      .link_li
      .get(link_idx)
      .map_or(LinkCaps::NONE, |l| l.meta().caps);
    let path_id = self
      .session
      .borrow_mut()
      .add_path_with_caps(idx16, remote, caps, now)
      .ok()?;
    let mut bind_li = self.bind_li.borrow_mut();
    if path_id == bind_li.len() {
      bind_li.push((link_idx, remote));
    }
    Some(path_id)
  }

  /// Path id for `(link_idx, src)`; registers verified peer pairs lazily.
  fn route(&self, link_idx: usize, src: LinkAddr, now: Instant) -> Option<usize> {
    if let Some(path_id) = self.find_path(link_idx, src) {
      return Some(path_id);
    }
    let can_add = {
      let session = self.session.borrow();
      session.path_li_len() < session.path_max()
        && (session.role() == Role::Server || session.is_known_peer(src))
    };
    if !can_add {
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
    let pair_li = self
      .session
      .borrow_mut()
      .plan_peer_port_expansion(base, self.link_li.len());
    for (link_idx, remote) in pair_li {
      self.try_add_path(link_idx, remote, now);
    }
  }

  fn enqueue_send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    let mut session = self.session.borrow_mut();
    session.queue_send(stream, data)?;
    if fin {
      let _ = session.finish_stream(stream);
    }
    Ok(())
  }

  /// Drains pending backpressured sends first, then worker commands.
  fn apply_cmd_li(&self, now: Instant) {
    let mut pending = mem::take(&mut *self.pending_send.borrow_mut());
    while let Some((stream, data, fin)) = pending.pop_front() {
      if matches!(
        self.enqueue_send(stream, data.clone(), fin),
        Err(Error::WindowFull)
      ) {
        pending.push_front((stream, data, fin));
        *self.pending_send.borrow_mut() = pending;
        return;
      }
    }
    if self.disconnected_deadline.get().is_some() {
      return;
    }
    loop {
      match self.cmd_rx.try_recv() {
        Ok(ShardCmd::Send { stream, data, fin }) => {
          if matches!(
            self.enqueue_send(stream, data.clone(), fin),
            Err(Error::WindowFull)
          ) {
            self
              .pending_send
              .borrow_mut()
              .push_back((stream, data, fin));
            return;
          }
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
          reply.send(id);
        }
        Ok(ShardCmd::Close { reply }) => {
          self.close_waiter_li.borrow_mut().push(reply);
          self.session.borrow_mut().close(CloseReason::Normal, now);
        }
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => {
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

  /// Feeds inbound datagrams into the session and returns slab pages to the pool.
  fn drain_inbox(&self, now: Instant) {
    let inbox = mem::take(&mut *self.inbox.borrow_mut());
    for pkt in inbox {
      if let Some(path_id) = self.route(pkt.link_idx, pkt.src, now) {
        let slice = pkt.page.as_slice();
        if slice.len() >= 2 && slice[1] == PacketKind::Data.to_u8() {
          let raw = {
            let mut arena = self.rx_arena.borrow_mut();
            if arena.capacity() < slice.len() {
              *arena = BytesMut::with_capacity(RX_ARENA_CAP.max(slice.len()));
            }
            arena.extend_from_slice(slice);
            arena.split().freeze()
          };
          let _ = self
            .session
            .borrow_mut()
            .on_datagram_bytes(path_id, raw, now);
        } else {
          let _ = self.session.borrow_mut().on_datagram(path_id, slice, now);
        }
      }
      self.pool.borrow_mut().put(pkt.page);
    }
  }

  /// Hands delivered chunks to the bounded shard channel without dropping on
  /// backpressure.
  fn deliver_chunk_li(&self) {
    loop {
      let chunk = {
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
      if let Err(err) = self.chunk_tx.try_send(chunk) {
        if let TrySendError::Full(returned) = err {
          *self.pending_chunk.borrow_mut() = Some(returned);
        }
        return;
      }
    }
  }

  /// Attempts one Linux `UDP_SEGMENT` coalesced send from the front of `queue`.
  fn try_flush_gso(&self, link: &L, remote: LinkAddr, queue: &mut VecDeque<SlabPage>) -> bool {
    if !link.gso_enabled() || queue.len() < 2 {
      return false;
    }
    let seg_len = queue.front().map_or(0, SlabPage::len);
    if !(GSO_SEG_MIN..=usize::from(u16::MAX)).contains(&seg_len) {
      return false;
    }
    let mut run = 1usize;
    let mut total_bytes = seg_len;
    for page in queue.iter().skip(1).take(GSO_SEG_MAX - 1) {
      let next_len = page.len();
      if next_len == 0 || total_bytes + next_len > GSO_BYTE_MAX || next_len > seg_len {
        break;
      }
      total_bytes += next_len;
      run += 1;
      if next_len < seg_len {
        // Only the final segment of a GSO batch may be shorter than `seg_len`.
        break;
      }
    }
    if run < 2 {
      return false;
    }
    let seg_li: [&[u8]; GSO_SEG_MAX] = {
      let mut arr: [&[u8]; GSO_SEG_MAX] = [&[]; GSO_SEG_MAX];
      for (slot, page) in arr.iter_mut().zip(queue.iter()).take(run) {
        *slot = page.as_slice();
      }
      arr
    };
    let ok = matches!(
      link.try_send_gso_vectored(
        &remote,
        &seg_li[..run],
        u16::try_from(seg_len).unwrap_or(u16::MAX),
      ),
      Some(Ok(_))
    );
    if ok {
      let mut pool = self.pool.borrow_mut();
      for _ in 0..run {
        if let Some(page) = queue.pop_front() {
          pool.put(page);
        }
      }
    }
    ok
  }

  /// Attempts one batched non-blocking `sendmmsg` flush across queued pages.
  fn try_flush_mmsg(&self, link: &L, remote: LinkAddr, queue: &mut VecDeque<SlabPage>) -> bool {
    let batch_cnt = queue.len().min(TX_MMSG_BATCH);
    if batch_cnt < 2 {
      return false;
    }
    let mut pkt_arr: [&[u8]; TX_MMSG_BATCH] = [&[]; TX_MMSG_BATCH];
    for (slot, page) in pkt_arr.iter_mut().zip(queue.iter()).take(batch_cnt) {
      *slot = page.as_slice();
    }
    match link.try_send_mmsg(&remote, &pkt_arr[..batch_cnt]) {
      Some(Ok(sent)) if sent > 0 => {
        let take = sent.min(batch_cnt);
        let mut pool = self.pool.borrow_mut();
        for _ in 0..take {
          if let Some(page) = queue.pop_front() {
            pool.put(page);
          }
        }
        true
      }
      _ => false,
    }
  }

  /// Drains `queue` over `(link, remote)` using GSO batches, `sendmmsg`, synchronous
  /// non-blocking `sendto`, and finally async `send_to`, recycling every page.
  async fn flush_path_queue(&self, link: &L, remote: LinkAddr, queue: &mut VecDeque<SlabPage>) {
    while !queue.is_empty() {
      if self.try_flush_gso(link, remote, queue) {
        continue;
      }
      if self.try_flush_mmsg(link, remote, queue) {
        continue;
      }
      let Some(page) = queue.pop_front() else {
        break;
      };
      if let Some(res) = link.try_send_to(&remote, page.as_slice()) {
        self.pool.borrow_mut().put(page);
        if let Err(ref err) = res
          && is_fatal_tx_err(err)
        {
          break;
        }
      } else {
        let (res, returned) = link.send_to(&remote, page).await;
        self.pool.borrow_mut().put(returned);
        if let Err(ref err) = res
          && is_fatal_tx_err(err)
        {
          break;
        }
      }
    }
    if !queue.is_empty() {
      let mut pool = self.pool.borrow_mut();
      while let Some(page) = queue.pop_front() {
        pool.put(page);
      }
    }
  }

  /// One driver round; returns `(alive, emitted_any)`.
  async fn drive(&self, now: Instant) -> (bool, bool) {
    // Process incoming ACKs/window updates first to free send window before pumping commands.
    self.drain_inbox(now);
    self.apply_cmd_li(now);
    self.expand(now);
    self.deliver_chunk_li();
    // Close only after queued writes flush/ack or once the disconnect grace window expires.
    if let Some(deadline) = self.disconnected_deadline.get()
      && !self.session.borrow().is_closed()
      && (now >= deadline
        || (self.pending_send.borrow().is_empty() && !self.session.borrow().has_tx_backlog()))
    {
      self.session.borrow_mut().close(CloseReason::Normal, now);
    }
    // Collect datagrams first into per-path queues: the emit closure cannot await.
    let mut bucket_li = mem::take(&mut *self.tx_bucket_li.borrow_mut());
    for q in &mut bucket_li {
      q.clear();
    }
    let mut did_tx = false;
    self
      .session
      .borrow_mut()
      .poll_transmit(now, &mut |path_id, buf| {
        let mut page = self.pool.borrow_mut().take();
        page.copy_from(buf);
        if bucket_li.len() <= path_id {
          bucket_li.resize_with(path_id + 1, VecDeque::new);
        }
        bucket_li[path_id].push_back(page);
        did_tx = true;
        buf.len()
      });
    if did_tx {
      for want_reliable in [false, true] {
        for (path_id, queue) in bucket_li.iter_mut().enumerate() {
          if queue.is_empty() {
            continue;
          }
          let bind = self.bind_li.borrow().get(path_id).copied();
          if let Some((link_idx, remote)) = bind
            && let Some(link) = self.link_li.get(link_idx)
          {
            let is_rel = link.meta().caps.contains(LinkCaps::RELIABLE_STREAM);
            if is_rel == want_reliable {
              self.flush_path_queue(link, remote, queue).await;
            }
          } else if !want_reliable {
            let mut pool = self.pool.borrow_mut();
            while let Some(page) = queue.pop_front() {
              pool.put(page);
            }
          }
        }
      }
    }
    *self.tx_bucket_li.borrow_mut() = bucket_li;
    {
      let session = self.session.borrow();
      let state_tag = match session.state() {
        SessionState::Handshaking => 0u8,
        SessionState::Active => 1u8,
        SessionState::Closed(_) => 2u8,
      };
      if state_tag != self.last_pub_state.get()
        || now.saturating_duration_since(self.last_pub.get()) >= PUB_INTERVAL
      {
        self.last_pub_state.set(state_tag);
        self.last_pub.set(now);
        self.view.publish(&session);
      }
    }
    if now.saturating_duration_since(self.last_shrink.get()) >= SHRINK_INTERVAL {
      self.last_shrink.set(now);
      self.pool.borrow_mut().shrink_to(SHRINK_KEEP);
    }
    let (alive, closed_ready) = {
      let session = self.session.borrow();
      let ready = session.is_closed() && !session.close_pending();
      (!ready, ready)
    };
    if closed_ready {
      for reply in self.close_waiter_li.borrow_mut().drain(..) {
        reply.send(());
      }
    }
    (alive, did_tx)
  }
}

/// Spawns N RX tasks plus the pacing driver on the current compio runtime.
pub(crate) fn spawn_task_li<L: AsyncLink<SlabPage> + 'static>(core: Rc<Core<L>>, sig_rx: SigRx) {
  for link_idx in 0..core.link_li.len() {
    let core = Rc::clone(&core);
    spawn(async move {
      let Some(link) = core.link_li.get(link_idx) else {
        return;
      };
      let mut use_mmsg = true;
      let mut rx_batch_page: Vec<SlabPage> = Vec::with_capacity(RX_MMSG_BATCH);
      let mut out_arr = [(0usize, LinkAddr::unspec(LinkKind::UdpV4)); RX_MMSG_BATCH];
      loop {
        let page = { core.pool.borrow_mut().take() };
        let Some((res, mut page)) = ({
          let mut fut = pin!(link.recv_from(page));
          OrStop {
            stop: &core.stop,
            fut: fut.as_mut(),
          }
          .await
        }) else {
          break;
        };
        let (len, src) = match res {
          Ok(res) => res,
          Err(err) => {
            core.pool.borrow_mut().put(page);
            if core.stop.is_stopped() || is_fatal_rx_err(&err) {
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
        core.inbox.borrow_mut().push(InPkt {
          link_idx,
          src,
          page,
        });
        let mut drained = 0usize;
        if use_mmsg {
          while drained < RX_DRAIN_MAX {
            let need = (RX_DRAIN_MAX - drained).min(RX_MMSG_BATCH);
            {
              let mut pool = core.pool.borrow_mut();
              for _ in 0..need {
                let mut batch_page = pool.take();
                batch_page.prepare_for_rx();
                rx_batch_page.push(batch_page);
              }
            }
            let mmsg_res = {
              let mut it = rx_batch_page.iter_mut();
              let mut slice_arr: [&mut [u8]; RX_MMSG_BATCH] =
                array::from_fn(|_| it.next().map_or(&mut [][..], SlabPage::as_mut_slice));
              link.try_recv_mmsg(&mut slice_arr[..need], &mut out_arr[..need])
            };
            match mmsg_res {
              Some(Ok(n)) => {
                let take = n.min(need);
                drained += take;
                let mut inbox = core.inbox.borrow_mut();
                let mut extra_drain = rx_batch_page.drain(..);
                for &(nbyte, extra_src) in &out_arr[..take] {
                  if let Some(mut extra_page) = extra_drain.next() {
                    extra_page.truncate(nbyte);
                    inbox.push(InPkt {
                      link_idx,
                      src: extra_src,
                      page: extra_page,
                    });
                  }
                }
                drop(inbox);
                let mut pool = core.pool.borrow_mut();
                for rem in extra_drain {
                  pool.put(rem);
                }
                if take < need {
                  break;
                }
              }
              None => {
                use_mmsg = false;
                let mut pool = core.pool.borrow_mut();
                for rem in rx_batch_page.drain(..) {
                  pool.put(rem);
                }
                break;
              }
              Some(Err(_)) => {
                let mut pool = core.pool.borrow_mut();
                for rem in rx_batch_page.drain(..) {
                  pool.put(rem);
                }
                break;
              }
            }
          }
        }
        if !use_mmsg {
          while drained < RX_DRAIN_MAX {
            let mut extra_page = core.pool.borrow_mut().take();
            extra_page.prepare_for_rx();
            let Some(Ok((n, extra_src))) = link.try_recv_from(extra_page.as_mut_slice()) else {
              core.pool.borrow_mut().put(extra_page);
              break;
            };
            extra_page.truncate(n);
            core.inbox.borrow_mut().push(InPkt {
              link_idx,
              src: extra_src,
              page: extra_page,
            });
            drained += 1;
          }
        }
        let _ = core.sig_tx.try_send(());
      }
    })
    .detach();
  }
  spawn(async move {
    let mut burst_round = 0u16;
    loop {
      // Drain pre-drive wakeups before inbox/command handling so wakeups
      // arriving during async `send_to` stay armed for the next wait.
      while sig_rx.try_recv().is_ok() {}
      let (alive, did_tx) = core.drive(Instant::now()).await;
      if !alive {
        core.stop.trigger();
        for reply in core.close_waiter_li.borrow_mut().drain(..) {
          reply.send(());
        }
        break;
      }
      if !core.inbox.borrow().is_empty() {
        burst_round += 1;
        if burst_round >= BURST_ROUND_MAX {
          burst_round = 0;
          yield_once().await;
        }
        continue;
      }
      let now = Instant::now();
      let horizon = now + TICK_MAX;
      let deadline = core
        .session
        .borrow()
        .next_timer(now)
        .map_or(horizon, |at| at.min(horizon));
      let effective = if deadline <= now {
        if did_tx {
          burst_round = 0;
          yield_once().await;
          continue;
        }
        now + SPIN_FLOOR
      } else {
        deadline
      };
      let before = Instant::now();
      let _ = timeout_at(effective, sig_rx.recv()).await;
      if Instant::now().saturating_duration_since(before) < Duration::from_micros(50) {
        burst_round += 1;
        if burst_round >= BURST_ROUND_MAX {
          burst_round = 0;
          yield_once().await;
        }
      } else {
        burst_round = 0;
      }
    }
  })
  .detach();
}
