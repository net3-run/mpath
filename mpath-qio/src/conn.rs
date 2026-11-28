use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  net::SocketAddr,
  rc::{Rc, Weak},
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use ihash::{HashMap, HashMapExt};
use mpath_core::{
  Chunk, Error, MpConfig, MpSession, PathStat, Result, Role, SessionStats, StreamClass,
  wire::CloseReason,
};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_punch::PunchedPath;
use qio::{
  sync::{AbortSource, Notify},
  time::timeout,
};

use super::{
  driver::{ConnView, Core, add_punched_path as driver_add_punched_path, spawn_task_li},
  pump::{RX_ARENA_CAP, SLAB_PREALLOC},
  shard::{MpShardHandle, close_chan, shard_data_chan_li, sig_chan},
  slab::{LocalSlabPool, SlabPage},
  udp::QioUdpLink,
};

/// Reactor-local hot-adder handle allowing background tasks (such as secondary
/// address-family hole punching) to append paths into a live [`QioMpConn`].
pub struct QioMpPathAdder<L: AsyncLink<SlabPage>> {
  core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> Clone for QioMpPathAdder<L> {
  fn clone(&self) -> Self {
    Self {
      core: Weak::clone(&self.core),
    }
  }
}

impl<L: AsyncLink<SlabPage> + 'static> QioMpPathAdder<L> {
  /// Returns `true` while the target session core is still live.
  #[must_use]
  pub fn is_alive(&self) -> bool {
    self.core.strong_count() > 0
  }

  /// Appends one zero-fd [`PunchedPath`] to the live multipath session and starts its RX loop.
  pub fn add_punched_path(&self, path: PunchedPath<L>) -> Result<usize> {
    let Some(core) = self.core.upgrade() else {
      return Err(Error::Closed(CloseReason::Normal));
    };
    driver_add_punched_path(&core, path)
  }

  /// Appends a batch of [`PunchedPath`] entries, returning assigned path ids.
  pub fn add_punched_path_li(&self, path_li: Vec<PunchedPath<L>>) -> Vec<usize> {
    let mut id_li = Vec::with_capacity(path_li.len());
    for path in path_li {
      match self.add_punched_path(path) {
        Ok(id) => id_li.push(id),
        Err(_) => break,
      }
    }
    id_li
  }
}

/// Lightweight non-owning telemetry reader for background progress monitors.
pub struct QioMpTelemetry<L: AsyncLink<SlabPage>> {
  core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> Clone for QioMpTelemetry<L> {
  fn clone(&self) -> Self {
    Self {
      core: Weak::clone(&self.core),
    }
  }
}

impl<L: AsyncLink<SlabPage> + 'static> QioMpTelemetry<L> {
  fn sum_path(&self, mut read: impl FnMut(&MpSession, usize) -> u64) -> u64 {
    self
      .core
      .upgrade()
      .map(|core| {
        let session = core.session.borrow();
        (0..session.path_cnt()).fold(0u64, |acc, id| acc.saturating_add(read(&session, id)))
      })
      .unwrap_or(0)
  }

  /// Returns total cumulative ACKed TX bytes across all live paths.
  #[must_use]
  pub fn path_delivered_total(&self) -> u64 {
    self.sum_path(|session, id| session.path_delivered(id))
  }

  /// Returns total accepted inbound payload bytes across all live paths.
  #[must_use]
  pub fn path_rx_total(&self) -> u64 {
    self.sum_path(|session, id| session.path_rx_byte(id))
  }

  /// Returns combined delivered TX + accepted RX payload bytes in a single lock pass.
  #[must_use]
  pub fn total_byte(&self) -> u64 {
    self.sum_path(|session, id| {
      session
        .path_delivered(id)
        .saturating_add(session.path_rx_byte(id))
    })
  }
}

/// Connection handle; the driver task keeps running until closed.
pub struct QioMpConn<L: AsyncLink<SlabPage>> {
  handle: MpShardHandle,
  view: Rc<ConnView>,
  core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> QioMpConn<L> {
  /// Binds the connection to its live core, keeping the reactor tasks
  /// referenced until the handle drops.
  fn attach(mut self, core: &Rc<Core<L>>) -> Self {
    self.core = Rc::downgrade(core);
    self
  }
}

impl<L: AsyncLink<SlabPage> + 'static> QioMpConn<L> {
  /// Dials `peer_addr_li` over the given links and spawns the driver tasks.
  pub fn connect(link_li: Vec<L>, peer_addr_li: Vec<LinkAddr>, cfg: MpConfig) -> Result<Self> {
    Ok(build(Role::Client, link_li, peer_addr_li, cfg)?.1)
  }

  /// Server-side single-session connection over pre-bound links.
  pub fn listen(link_li: Vec<L>, cfg: MpConfig) -> Result<Self> {
    Ok(build(Role::Server, link_li, Vec::new(), cfg)?.1)
  }

  /// Builds a session directly over zero-fd [`PunchedPath`] pairs produced by a
  /// NAT hole-punch coordinator, preserving exact 1:1 `(link, remote)` paths
  /// for both `Role::Client` and `Role::Server`.
  pub fn from_punched(role: Role, path_li: Vec<PunchedPath<L>>, cfg: MpConfig) -> Result<Self> {
    if path_li.is_empty() {
      return Err(Error::NoPath);
    }
    let now = Instant::now();
    // Punched paths already pin every 1:1 local/remote NAT mapping; omit private
    // local ports from Hello/HelloAck and mark expanded so zero ghost paths spawn.
    let mut session = MpSession::new(role, cfg, Vec::new(), now)?;
    let mut link_li = Vec::with_capacity(path_li.len());
    let mut bind_li = Vec::with_capacity(path_li.len());
    for p in path_li {
      if session.path_li_len() >= session.path_max() {
        break;
      }
      session.register_peer_addr(p.remote);
      let link_idx = link_li.len();
      let idx16 = u16::try_from(link_idx).map_err(|_| Error::NoPath)?;
      let meta = p.link.meta();
      let caps = meta.caps;
      let mtu = meta.mtu;
      let path_id = session.add_path_with_meta(idx16, p.remote, caps, mtu, now)?;
      if path_id == bind_li.len() {
        bind_li.push((link_idx, p.remote));
      }
      link_li.push(p.link);
    }
    session.mark_expanded();
    Ok(spawn_built(session, link_li, bind_li).1)
  }

  /// Shard handle for cross-core workers.
  #[must_use]
  pub fn handle(&self) -> &MpShardHandle {
    &self.handle
  }

  /// Consumes the connection wrapper and returns the owned shard handle so it
  /// can be moved across OS threads while the reactor tasks continue running.
  #[must_use]
  pub fn into_handle(self) -> MpShardHandle {
    self.handle
  }

  /// Bound local addresses of the underlying links.
  #[must_use]
  pub fn local_addr_li(&self) -> Vec<LinkAddr> {
    self
      .core
      .upgrade()
      .map(|core| {
        core
          .link_li
          .borrow()
          .iter()
          .map(|link| link.meta().local)
          .collect()
      })
      .unwrap_or_default()
  }

  /// Returns a cloneable hot-adder handle for dynamically appending punched paths.
  #[must_use]
  pub fn path_adder(&self) -> QioMpPathAdder<L> {
    QioMpPathAdder {
      core: Weak::clone(&self.core),
    }
  }

  /// Hot-adds one [`PunchedPath`] onto this live multipath session.
  pub fn add_punched_path(&self, path: PunchedPath<L>) -> Result<usize> {
    self.path_adder().add_punched_path(path)
  }

  /// Hot-adds multiple [`PunchedPath`] instances onto this live multipath session.
  pub fn add_punched_path_li(&self, path_li: Vec<PunchedPath<L>>) -> Vec<usize> {
    self.path_adder().add_punched_path_li(path_li)
  }

  /// Per-path cumulative acked byte counts on the live session.
  #[must_use]
  pub fn path_delivered_li(&self) -> Vec<u64> {
    self
      .core
      .upgrade()
      .map(|core| {
        let session = core.session.borrow();
        (0..session.path_cnt())
          .map(|id| session.path_delivered(id))
          .collect()
      })
      .unwrap_or_default()
  }

  /// Per-path accepted inbound data payload byte counts on the live session.
  #[must_use]
  pub fn path_rx_byte_li(&self) -> Vec<u64> {
    self
      .core
      .upgrade()
      .map(|core| {
        let session = core.session.borrow();
        (0..session.path_cnt())
          .map(|id| session.path_rx_byte(id))
          .collect()
      })
      .unwrap_or_default()
  }

  /// Returns a non-owning telemetry reader usable inside detached tasks.
  #[must_use]
  pub fn telemetry(&self) -> QioMpTelemetry<L> {
    QioMpTelemetry {
      core: Weak::clone(&self.core),
    }
  }

  /// Waits until the handshake completes, bounded by `dur`.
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

  /// Latest driver-published session statistics.
  #[must_use]
  pub fn stats(&self) -> SessionStats {
    *self.view.stats.borrow()
  }

  /// True once the multipath handshake completed and the session is active.
  #[must_use]
  pub fn is_established(&self) -> bool {
    self.view.state() == 1
  }

  /// Copies the driver-published per-path snapshots into `out`.
  pub fn path_stat_into(&self, out: &mut Vec<PathStat>) {
    out.clear();
    out.extend_from_slice(&self.view.path_stat.borrow());
  }

  /// Timestamp of the last authenticated inbound packet processed by the driver.
  #[must_use]
  pub fn last_recv_at(&self) -> Instant {
    self.view.last_recv_at.get()
  }

  /// Smallest smoothed RTT published across live paths.
  #[must_use]
  pub fn srtt(&self) -> Duration {
    self.view.stats.borrow().srtt
  }

  /// Sends one unreliable low-latency datagram.
  pub async fn send_datagram(&self, data: Bytes) -> Result<()> {
    self.handle.send_datagram(data).await
  }

  /// Non-blocking unreliable datagram send.
  pub fn try_send_datagram(&self, data: Bytes) -> Result<()> {
    self.handle.try_send_datagram(data)
  }

  /// Receives the next delivered unreliable datagram.
  pub async fn recv_datagram(&self) -> Option<Bytes> {
    self.handle.recv_datagram().await
  }

  /// Non-blocking unreliable datagram receive.
  pub fn try_recv_datagram(&self) -> Option<Bytes> {
    self.handle.try_recv_datagram()
  }

  /// Opens one ordered/unordered stream.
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

  /// Gracefully closes the connection.
  pub async fn close(&self) -> Result<()> {
    let _ = CloseReason::Normal;
    self.handle.close().await
  }
}

fn collect_local_port_li<'a, L: AsyncLink<SlabPage> + 'a>(
  iter: impl Iterator<Item = &'a L>,
) -> Vec<u16> {
  iter
    .filter_map(|link| {
      link
        .meta()
        .local
        .to_socket_addr()
        .ok()
        .map(|sa| sa.port())
        .filter(|&port| port != 0)
    })
    .collect()
}

fn spawn_built<L: AsyncLink<SlabPage> + 'static>(
  session: MpSession,
  link_li: Vec<L>,
  bind_li: Vec<(usize, LinkAddr)>,
) -> (Rc<Core<L>>, QioMpConn<L>) {
  let (cmd_tx, cmd_rx, chunk_tx, chunk_rx, dgram_tx, dgram_rx) = shard_data_chan_li();
  let (sig_tx, sig_rx) = sig_chan(1);
  let (close_tx, close_rx) = close_chan();
  let view = Rc::new(ConnView::new());
  let now = Instant::now();
  let mut path_map = HashMap::with_capacity(bind_li.len());
  for (path_id, &pair) in bind_li.iter().enumerate() {
    path_map.insert(pair, path_id);
  }
  let core = Rc::new(Core {
    session: RefCell::new(session),
    inbox: RefCell::new(Vec::new()),
    pool: LocalSlabPool::new(SLAB_PREALLOC),
    tx_bucket_li: RefCell::new(Vec::new()),
    tx_busy: RefCell::new(vec![false; link_li.len()]),
    pending_send: RefCell::new(VecDeque::new()),
    rx_arena: RefCell::new(BytesMut::with_capacity(RX_ARENA_CAP)),
    stop: AbortSource::new(),
    disconnected_deadline: Cell::new(None),
    close_cmd_deadline: Cell::new(None),
    tx_close_deadline: Cell::new(None),
    last_pub: Cell::new(now),
    last_pub_state: Cell::new(0),
    last_pub_busy: Cell::new(false),
    close_tx: RefCell::new(Some(close_tx)),
    link_li: RefCell::new(link_li.into_iter().map(Rc::new).collect()),
    bind_li: RefCell::new(bind_li),
    path_map: RefCell::new(path_map),
    dead_link_li: RefCell::new(Default::default()),
    pending_chunk: RefCell::new(None),
    chunk_tx,
    dgram_tx,
    cmd_rx: RefCell::new(Some(cmd_rx)),
    local_notify: Notify::new(),
    rx_live: Cell::new(0),
    rx_done: Notify::new(),
    view: Rc::clone(&view),
  });
  spawn_task_li(core.clone(), sig_rx);
  let handle = MpShardHandle::from_parts(cmd_tx, chunk_rx, dgram_rx, sig_tx, 0, close_rx);
  let conn = QioMpConn {
    handle,
    view,
    core: Weak::new(),
  }
  .attach(&core);
  (core, conn)
}

fn build<L: AsyncLink<SlabPage> + 'static>(
  role: Role,
  link_li: Vec<L>,
  peer_addr_li: Vec<LinkAddr>,
  cfg: MpConfig,
) -> Result<(Rc<Core<L>>, QioMpConn<L>)> {
  if link_li.is_empty() {
    return Err(Error::NoPath);
  }
  let now = Instant::now();
  let local_port_li = collect_local_port_li(link_li.iter());
  let mut session = MpSession::new(role, cfg, local_port_li, now)?;
  for addr in &peer_addr_li {
    session.register_peer_addr(*addr);
  }
  let mut bind_li = Vec::new();
  if !peer_addr_li.is_empty() {
    // Pair symmetric diagonal paths `(i % link_cnt, peer_addr_li[i % peer_cnt])`
    // so N x N forms N balanced 5-tuple UDP flows without wasting slots.
    // A client that knows only one server address starts with a single path and
    // lets `plan_peer_port_expansion` add the exact `(i, peer_port_i)` diagonal.
    let single_entry = role == Role::Client && peer_addr_li.len() == 1 && link_li.len() > 1;
    let pair_cnt = if single_entry {
      1
    } else {
      link_li.len().max(peer_addr_li.len())
    };
    for (link_idx, &peer_addr) in (0..link_li.len())
      .cycle()
      .zip(peer_addr_li.iter().cycle())
      .take(pair_cnt)
    {
      if session.path_li_len() >= session.path_max() {
        break;
      }
      let idx16 = u16::try_from(link_idx).map_err(|_| Error::NoPath)?;
      let meta = link_li[link_idx].meta();
      let path_id = session.add_path_with_meta(idx16, peer_addr, meta.caps, meta.mtu, now)?;
      if path_id == bind_li.len() {
        bind_li.push((link_idx, peer_addr));
      }
    }
  }
  Ok(spawn_built(session, link_li, bind_li))
}

enum ListenerBind {
  Pool { addr: SocketAddr, port_cnt: usize },
  Exact(Vec<SocketAddr>),
}

/// Server-side bind plan resolved lazily inside the `qio` runtime.
pub struct QioMpListener {
  bind: ListenerBind,
  cfg: MpConfig,
}

impl QioMpListener {
  /// Stores the bind plan; sockets actually bind inside [`Self::accept`].
  #[must_use]
  pub fn plan(addr: SocketAddr, port_cnt: usize, cfg: MpConfig) -> Self {
    Self {
      bind: ListenerBind::Pool { addr, port_cnt },
      cfg,
    }
  }

  /// Plans binding exact local addresses (e.g. reusing previously assigned
  /// ephemeral ports across sessions).
  #[must_use]
  pub fn plan_addr_li(addr_li: Vec<SocketAddr>, cfg: MpConfig) -> Self {
    Self {
      bind: ListenerBind::Exact(addr_li),
      cfg,
    }
  }

  /// Binds the pooled tuned UDP links and returns the serving connection.
  pub async fn accept(self) -> Result<QioMpConn<QioUdpLink>> {
    let link_li = match self.bind {
      ListenerBind::Pool { addr, port_cnt } => QioUdpLink::bind_pool(addr, port_cnt)?,
      ListenerBind::Exact(addr_li) => QioUdpLink::bind_addr_li(&addr_li)?,
    };
    QioMpConn::listen(link_li, self.cfg)
  }
}
