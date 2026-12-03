mod path;
mod rx;
mod session;

use std::{
  cell::{Cell, Ref, RefCell, RefMut},
  rc::Rc,
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use hio::sync::{AbortSource, Notify};
use ihash::{HashMap, HashSet};
use mpath_core::{MpSession, PathStat, SessionState, SessionStats, TxSink};
use mpath_link::{AsyncLink, Error as LinkError, LinkAddr};
pub(crate) use path::add_punched_path;
pub(crate) use rx::spawn_task_li;

use super::{
  session_drive::{PathTxState, SessionIo},
  slab::{LocalSlabPool, SlabPage},
};

/// Sub-ms sleep floor when `next_timer` sits in the past yet nothing could be emitted.
pub(crate) const SPIN_FLOOR: Duration = Duration::from_micros(150);
/// Maximum consecutive non-yielding burst rounds before yielding to sibling tasks.
pub(crate) const BURST_ROUND_MAX: u16 = 4;
/// Grace period to flush already-queued outbound data when all shard handles drop.
pub(crate) const DISCONNECT_DRAIN_MAX: Duration = Duration::from_secs(1);
/// Upper bound on waiting for queued stream bytes to be ACKed after an explicit
/// `close()` request before the session is forced closed.
pub(crate) const CLOSE_FLUSH_MAX: Duration = Duration::from_secs(5);
/// Minimum interval between unchanged state snapshots published to callers.
pub(crate) const PUB_INTERVAL: Duration = Duration::from_millis(20);

/// Path binding: link index and remote address.
pub(crate) type PathBinding = (usize, LinkAddr);

pub(crate) struct LinkSlot<L> {
  pub link: Rc<L>,
  pub stop: Rc<AbortSource>,
  pub epoch: u64,
}

pub(crate) struct SlabTxSink<'a, L: AsyncLink<SlabPage>> {
  pub pool: &'a LocalSlabPool,
  pub bucket_li: RefMut<'a, PathTxState>,
  pub link_li: Ref<'a, Vec<Option<LinkSlot<L>>>>,
  pub bind_li: Ref<'a, Vec<PathBinding>>,
  pub staged: Option<SlabPage>,
  pub did_tx: bool,
  pub exhausted: bool,
}

impl<L: AsyncLink<SlabPage>> SlabTxSink<'_, L> {
  #[inline]
  fn link_for(&self, path_id: usize) -> Option<&L> {
    let &(link_idx, _) = self.bind_li.get(path_id)?;
    self
      .link_li
      .get(link_idx)
      .and_then(Option::as_ref)
      .map(|s| Rc::as_ref(&s.link))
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
      return false;
    };
    if let Err(err) = link.seal_tx_buf(&mut page) {
      if matches!(err, LinkError::NonceExhausted) {
        self.exhausted = true;
      }
      return false;
    }
    self.bucket_li.ensure_path(path_id);
    self.bucket_li.bucket_li[path_id].push_back(page);
    self.did_tx = true;
    true
  }

  #[inline]
  fn abort(&mut self, _path_id: usize) {
    self.staged = None;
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
  pub link_idx: usize,
  pub link_gen: u64,
  pub src: LinkAddr,
  pub gso_seg: u16,
  pub ecn: u8,
  /// Per-segment plaintext offset for a buffer that still carries wire headers.
  pub head: u16,
  pub buf: InBuf,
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
  pub io: RefCell<SessionIo>,
  pub tx: RefCell<PathTxState>,
  pub inbox: RefCell<Vec<InPkt>>,
  pub pool: LocalSlabPool,
  pub rx_arena: RefCell<BytesMut>,
  pub stop: AbortSource,
  pub close_tx: RefCell<Option<super::shard::CloseTx>>,
  pub link_li: RefCell<Vec<Option<LinkSlot<L>>>>,
  pub next_link_gen: Cell<u64>,
  /// Path id -> `(link_idx, remote)`; mirrored for the transmit pump.
  pub bind_li: RefCell<Vec<PathBinding>>,
  /// Reverse O(1) lookup `(link_idx, remote) -> path_id`.
  pub path_map: RefCell<HashMap<PathBinding, usize>>,
  /// Link indexes whose carrier reported a fatal error; never route or expand onto them.
  pub dead_link_li: RefCell<HashSet<usize>>,
  pub local_notify: Notify,
  pub rx_live: Cell<usize>,
  pub tx_live: Cell<usize>,
  pub task_done: Notify,
}
