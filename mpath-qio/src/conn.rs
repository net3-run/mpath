use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  future::Future,
  net::SocketAddr,
  pin::Pin,
  rc::{Rc, Weak},
  task::{Context, Poll},
  time::{Duration, Instant},
};

use bytes::BytesMut;
use mpath_core::{Error, MpConfig, MpSession, Result, Role, SessionStats};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_punch::PunchedPath;
use qio::{sync::AbortSource, time::timeout};

use super::{
  driver::{ConnView, Core, RX_ARENA_CAP, SLAB_PREALLOC, spawn_task_li},
  shard::{MpShardHandle, shard_pair_full},
  slab::{LocalSlabPool, SlabPage},
  udp::QioUdpLink,
};

/// Connection handle; the driver task keeps running until closed.
pub struct QioMpConn<L: AsyncLink<SlabPage>> {
  handle: MpShardHandle,
  view: Rc<ConnView>,
  _core: Weak<Core<L>>,
}

impl<L: AsyncLink<SlabPage>> QioMpConn<L> {
  /// Binds the connection to its live core, keeping the reactor tasks
  /// referenced until the handle drops.
  fn attach(mut self, core: &Rc<Core<L>>) -> Self {
    self._core = Rc::downgrade(core);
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
      let caps = p.link.meta().caps;
      let path_id = session.add_path_with_caps(idx16, p.remote, caps, now)?;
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
      ._core
      .upgrade()
      .map(|core| core.link_li.iter().map(|link| link.meta().local).collect())
      .unwrap_or_default()
  }

  /// Per-path cumulative acked byte counts on the live session.
  #[must_use]
  pub fn path_delivered_li(&self) -> Vec<u64> {
    self
      ._core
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
      ._core
      .upgrade()
      .map(|core| {
        let session = core.session.borrow();
        (0..session.path_cnt())
          .map(|id| session.path_rx_byte(id))
          .collect()
      })
      .unwrap_or_default()
  }

  /// Waits until the handshake completes, bounded by `dur`.
  pub async fn wait_established(&self, dur: Duration) -> Result<u32> {
    struct WaitEst<'a>(&'a ConnView);

    impl Future for WaitEst<'_> {
      type Output = Result<u32>;

      fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.0.state() {
          1 => Poll::Ready(Ok(self.0.conv.get())),
          2 => Poll::Ready(Err(Error::Handshake)),
          _ => {
            self.0.register_waiter(cx.waker());
            match self.0.state() {
              1 => Poll::Ready(Ok(self.0.conv.get())),
              2 => Poll::Ready(Err(Error::Handshake)),
              _ => Poll::Pending,
            }
          }
        }
      }
    }

    timeout(dur, WaitEst(&self.view))
      .await
      .map_err(|_| Error::Handshake)?
  }

  /// Latest driver-published session statistics.
  #[must_use]
  pub fn stats(&self) -> SessionStats {
    *self.view.stats.borrow()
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
  let (cmd_tx, cmd_rx, chunk_tx, chunk_rx, sig_tx, sig_rx) = shard_pair_full();
  let view = Rc::new(ConnView::new());
  let now = Instant::now();
  let core = Rc::new(Core {
    session: RefCell::new(session),
    inbox: RefCell::new(Vec::new()),
    pool: RefCell::new(LocalSlabPool::new(SLAB_PREALLOC)),
    tx_bucket_li: RefCell::new(Vec::new()),
    pending_send: RefCell::new(VecDeque::new()),
    rx_arena: RefCell::new(BytesMut::with_capacity(RX_ARENA_CAP)),
    stop: AbortSource::new(),
    disconnected_deadline: Cell::new(None),
    last_pub: Cell::new(now),
    last_pub_state: Cell::new(0),
    last_shrink: Cell::new(now),
    close_waiter_li: RefCell::new(Vec::new()),
    link_li,
    bind_li: RefCell::new(bind_li),
    pending_chunk: RefCell::new(None),
    chunk_tx,
    cmd_rx,
    sig_tx: sig_tx.clone(),
    view: Rc::clone(&view),
  });
  spawn_task_li(core.clone(), sig_rx);
  let handle = MpShardHandle::from_parts(cmd_tx, chunk_rx, sig_tx, view.wire_rate_arc());
  let conn = QioMpConn {
    handle,
    view,
    _core: Weak::new(),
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
    let pair_cnt = link_li.len().max(peer_addr_li.len());
    for (link_idx, &peer_addr) in (0..link_li.len())
      .cycle()
      .zip(peer_addr_li.iter().cycle())
      .take(pair_cnt)
    {
      if session.path_li_len() >= session.path_max() {
        break;
      }
      let idx16 = u16::try_from(link_idx).map_err(|_| Error::NoPath)?;
      let caps = link_li[link_idx].meta().caps;
      let path_id = session.add_path_with_caps(idx16, peer_addr, caps, now)?;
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
