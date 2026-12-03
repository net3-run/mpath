use std::{
  cell::{Cell, RefCell},
  io::ErrorKind,
  net::SocketAddr,
  ops::Deref,
  rc::{Rc, Weak},
  time::{Duration, Instant},
};

use bytes::BytesMut;
use hio::{
  sync::{AbortSource, Notify},
  time::sleep,
};
use ihash::{HashMap, HashMapExt};
use mpath_core::{Error, MpConfig, MpSession, Result, Role, wire::CloseReason};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_punch::PunchedPath;

use super::{
  driver::{ConnView, Core, LinkSlot, add_punched_path as driver_add_punched_path, spawn_task_li},
  handle::MpSessionHandle,
  pump::{RX_ARENA_CAP, SLAB_PREALLOC},
  session_drive::{PathTxState, SessionIo},
  shard::{MpShardHandle, close_chan, shard_data_chan_li, sig_chan},
  slab::{LocalSlabPool, SlabPage},
  udp::HioUdpLink,
};

/// Reactor-local hot-adder handle allowing background tasks (such as secondary
/// address-family hole punching) to append paths into a live [`HioMpConn`].
pub struct HioMpPathAdder<L: AsyncLink<SlabPage>> {
  core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> Clone for HioMpPathAdder<L> {
  fn clone(&self) -> Self {
    Self {
      core: Weak::clone(&self.core),
    }
  }
}

impl<L: AsyncLink<SlabPage> + 'static> HioMpPathAdder<L> {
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
pub struct HioMpTelemetry<L: AsyncLink<SlabPage>> {
  core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> Clone for HioMpTelemetry<L> {
  fn clone(&self) -> Self {
    Self {
      core: Weak::clone(&self.core),
    }
  }
}

impl<L: AsyncLink<SlabPage> + 'static> HioMpTelemetry<L> {
  fn sum_path(&self, mut read: impl FnMut(&MpSession, usize) -> u64) -> u64 {
    self
      .core
      .upgrade()
      .map(|core| {
        let io = core.io.borrow();
        (0..io.session.path_cnt()).fold(0u64, |acc, id| acc.saturating_add(read(&io.session, id)))
      })
      .unwrap_or(0)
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

/// Reactor core paired with its public connection handle.
type BuiltConn<L> = (Rc<Core<L>>, HioMpConn<L>);

/// Connection handle; the driver task keeps running until closed.
pub struct HioMpConn<L: AsyncLink<SlabPage>> {
  session: MpSessionHandle,
  core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> Deref for HioMpConn<L> {
  type Target = MpSessionHandle;
  fn deref(&self) -> &Self::Target {
    &self.session
  }
}

impl<L: AsyncLink<SlabPage>> HioMpConn<L> {
  /// Binds the connection to its live core, keeping the reactor tasks
  /// referenced until the handle drops.
  fn attach(mut self, core: &Rc<Core<L>>) -> Self {
    self.core = Rc::downgrade(core);
    self
  }
}

impl<L: AsyncLink<SlabPage> + 'static> HioMpConn<L> {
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
  pub const fn handle(&self) -> &MpShardHandle {
    self.session.handle()
  }

  /// Consumes the connection wrapper and returns the owned shard handle so it
  /// can be moved across OS threads while the reactor tasks continue running.
  #[must_use]
  pub fn into_handle(self) -> MpShardHandle {
    self.session.into_handle()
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
          .flatten()
          .map(|slot| slot.link.meta().local)
          .collect()
      })
      .unwrap_or_default()
  }

  /// Returns a cloneable hot-adder handle for dynamically appending punched paths.
  #[must_use]
  pub fn path_adder(&self) -> HioMpPathAdder<L> {
    HioMpPathAdder {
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
        let io = core.io.borrow();
        (0..io.session.path_cnt())
          .map(|id| io.session.path_delivered(id))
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
        let io = core.io.borrow();
        (0..io.session.path_cnt())
          .map(|id| io.session.path_rx_byte(id))
          .collect()
      })
      .unwrap_or_default()
  }

  /// Returns a non-owning telemetry reader usable inside detached tasks.
  #[must_use]
  pub fn telemetry(&self) -> HioMpTelemetry<L> {
    HioMpTelemetry {
      core: Weak::clone(&self.core),
    }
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
) -> BuiltConn<L> {
  let (cmd_tx, cmd_rx, chunk_tx, chunk_rx, dgram_tx, dgram_rx) = shard_data_chan_li();
  let (sig_tx, sig_rx) = sig_chan(1);
  let (close_tx, close_rx) = close_chan();
  let view = Rc::new(ConnView::new());
  let now = Instant::now();
  let mut path_map = HashMap::with_capacity(bind_li.len());
  for (path_id, &pair) in bind_li.iter().enumerate() {
    path_map.insert(pair, path_id);
  }
  let link_cnt = link_li.len();
  let slot_li = link_li
    .into_iter()
    .enumerate()
    .map(|(idx, link)| {
      Some(LinkSlot {
        link: Rc::new(link),
        stop: Rc::new(AbortSource::new()),
        epoch: u64::try_from(idx + 1).unwrap_or(1),
      })
    })
    .collect();
  let core = Rc::new(Core {
    io: RefCell::new(SessionIo::new(
      session,
      chunk_tx,
      dgram_tx,
      cmd_rx,
      Rc::clone(&view),
      now,
    )),
    tx: RefCell::new(PathTxState::new(link_cnt)),
    inbox: RefCell::new(Vec::new()),
    pool: LocalSlabPool::new(SLAB_PREALLOC),
    rx_arena: RefCell::new(BytesMut::with_capacity(RX_ARENA_CAP)),
    stop: AbortSource::new(),
    close_tx: RefCell::new(Some(close_tx)),
    link_li: RefCell::new(slot_li),
    next_link_gen: Cell::new(u64::try_from(link_cnt + 1).unwrap_or(1)),
    bind_li: RefCell::new(bind_li),
    path_map: RefCell::new(path_map),
    dead_link_li: RefCell::new(Default::default()),
    local_notify: Notify::new(),
    rx_live: Cell::new(0),
    tx_live: Cell::new(0),
    task_done: Notify::new(),
  });
  spawn_task_li(core.clone(), sig_rx);
  let handle = MpShardHandle::from_parts(cmd_tx, chunk_rx, dgram_rx, sig_tx, 0, close_rx);
  let conn = HioMpConn {
    session: MpSessionHandle::from_parts(handle, view),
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
) -> Result<BuiltConn<L>> {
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

/// Server-side bind plan resolved lazily inside the `hio` runtime.
pub struct HioMpListener {
  bind: ListenerBind,
  cfg: MpConfig,
}

/// Bounded wait for a just-closed socket to leave the I/O core. Linux releases
/// a closed UDP socket asynchronously, so rebinding the same ephemeral port can
/// race the close even after the session has acknowledged shutdown.
const BIND_RETRY_CNT: usize = 40;
const BIND_RETRY_DELAY: Duration = Duration::from_millis(5);

async fn bind_retry(mut bind: impl FnMut() -> Result<Vec<HioUdpLink>>) -> Result<Vec<HioUdpLink>> {
  let mut attempt = 0usize;
  loop {
    match bind() {
      Ok(link_li) => return Ok(link_li),
      Err(Error::Io(err)) if err.kind() == ErrorKind::AddrInUse && attempt < BIND_RETRY_CNT => {
        attempt += 1;
        sleep(BIND_RETRY_DELAY).await;
      }
      Err(err) => return Err(err),
    }
  }
}

impl HioMpListener {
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
  pub async fn accept(self) -> Result<HioMpConn<HioUdpLink>> {
    let link_li = match self.bind {
      ListenerBind::Pool { addr, port_cnt } => {
        bind_retry(|| HioUdpLink::bind_pool(addr, port_cnt)).await?
      }
      ListenerBind::Exact(addr_li) => bind_retry(|| HioUdpLink::bind_addr_li(&addr_li)).await?,
    };
    HioMpConn::listen(link_li, self.cfg)
  }
}
