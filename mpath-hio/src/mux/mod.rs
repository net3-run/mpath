mod attach;
mod entry;
mod inner;
mod rx;
mod task;
mod wheel;

use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  io::Error as IoError,
  net::SocketAddr,
  ops::Deref,
  rc::{Rc, Weak},
  time::{Duration, Instant},
};

use attach::{SessionUdpCtx, spawn_mux_session_udp_rx, spawn_mux_tcp_rx};
use bytes::BytesMut;
use entry::{MuxEntry, take_tx_ctr};
use hio::{
  buf::SizeClass,
  rt::RuntimeBuilder,
  spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
  r#trait::DriverCfg,
};
use ihash::{HashMap, HashMapExt};
use inner::MuxInner;
use mpath_core::{Error, MpConfig, MpSession, Result, Role, wire::CloseReason};
use mpath_link::{AsyncLink, LinkAddr, LinkId};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ObfsLink, ReplayTable};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket};
use task::spawn_mux_task_li;
pub use wheel::MuxTimerWheel;

use super::{
  driver::ConnView,
  handle::MpSessionHandle,
  pump::{RX_ARENA_CAP, SLAB_PREALLOC},
  session_drive::{PathTxState, SessionIo},
  shard::{MpShardHandle, close_chan, shard_data_chan_li, sig_chan},
  slab::{LocalSlabPool, SlabPage},
  tcp::{TcpLink, TcpListener},
  udp::HioUdpLink,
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
/// Default submission queue capacity for a multi-session mux reactor.
const MUX_SQ_CAP: u32 = 1024;
/// Default registered fixed file-descriptor slots for a mux reactor.
const MUX_FIXED_FD_CAP: u32 = 1024;

/// Largest slab block the arena pool can hand out (see `SizeClass::K64`).
const RX_PAGE_CAP_MAX: usize = SizeClass::K64.block_size();

/// Recommended `hio` driver geometry for [`HioMpMux`] servers: deep SQ ring and
/// registered fixed descriptor slots enabled.
#[must_use]
pub const fn mux_driver_cfg() -> DriverCfg {
  DriverCfg::new()
    .with_sq_cap(MUX_SQ_CAP)
    .with_fixed_fd_cap(MUX_FIXED_FD_CAP)
}

/// Preconfigured `hio` runtime builder applying [`mux_driver_cfg`].
#[must_use]
pub fn mux_runtime_builder() -> RuntimeBuilder {
  let cfg = mux_driver_cfg();
  RuntimeBuilder::new()
    .sq_cap(cfg.sq_cap)
    .fixed_fd_cap(cfg.fixed_fd_cap)
}

/// Largest obfuscated frame page for a carrier MTU: the link MTU payload plus
/// the obfs header, floored at the attach handshake frame and capped at the
/// largest allocatable slab block.
#[must_use]
#[inline]
pub fn tcp_rx_cap(mtu: u16) -> usize {
  usize::from(mtu)
    .saturating_add(OBFS_HDR_LEN)
    .clamp(OBFS_HDR_LEN + MUX_ATTACH_FRAME_LEN, RX_PAGE_CAP_MAX)
}

/// Handle to one registered session inside [`HioMpMux`].
pub struct MuxSessionHandle {
  session_id: u64,
  session: MpSessionHandle,
  mux: Weak<MuxInner>,
}

impl Deref for MuxSessionHandle {
  type Target = MpSessionHandle;
  fn deref(&self) -> &Self::Target {
    &self.session
  }
}

impl MuxSessionHandle {
  #[must_use]
  pub const fn session_id(&self) -> u64 {
    self.session_id
  }

  /// Borrowed inner shard handle for advanced stream usage.
  #[must_use]
  pub const fn handle(&self) -> &MpShardHandle {
    self.session.handle()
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
          .map(|e| e.session().path_cnt())
      })
      .unwrap_or(0)
  }
}

/// Multi-session `hio` reactor multiplexing obfuscated UDP and shared TCP ports by `ObfsKey::session_id()`.
pub struct HioMpMux {
  inner: Rc<MuxInner>,
}

impl Drop for HioMpMux {
  fn drop(&mut self) {
    self.inner.stop.abort();
  }
}

impl HioMpMux {
  /// Starts a single-thread multiplexer over pre-bound `udp_li` and `tcp_listener_li`.
  pub fn new(udp_li: Vec<HioUdpLink>, tcp_listener_li: Vec<TcpListener>) -> Result<Self> {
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
      timer_wheel: RefCell::new(MuxTimerWheel::new(now)),
      expired_scratch: RefCell::new(Vec::new()),
      rx_arena: RefCell::new(BytesMut::with_capacity(RX_ARENA_CAP)),
      wake_tx,
      local_notify: Notify::new(),
      stop: AbortSource::new(),
      base: now,
      last_shrink: Cell::new(now),
    });
    spawn_mux_task_li(Rc::clone(&inner), wake_rx);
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
      .is_some_and(|e| !e.session().is_active())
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
    let timer_slot = self.inner.timer_wheel.borrow_mut().alloc_slot(sid);
    let entry = MuxEntry {
      key,
      // Grows on demand to cover 84 symmetric-NAT probes plus live paths.
      rx_replay: ReplayTable::new(),
      attach_ctr_li: VecDeque::new(),
      io: SessionIo::new(session, chunk_tx, dgram_tx, cmd_rx, Rc::clone(&view), now),
      tx: PathTxState::new(0),
      tx_ctr: 0,
      bind_li: Vec::new(),
      attached_stop_li: Vec::new(),
      udp_path_map: HashMap::new(),
      session_stop: Rc::new(AbortSource::new()),
      close_tx,
      dirty: false,
      timer_slot,
      tcp_reserved: 0,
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
      session: MpSessionHandle::from_parts(handle, view),
      mux: Rc::downgrade(&self.inner),
    })
  }

  /// Attaches an already-connected obfuscation-ready TCP stream to an active registered session.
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

  /// Attaches a session-dedicated punched UDP socket directly into `session_id`.
  pub fn attach_udp_link(
    &self,
    session_id: u64,
    link: HioUdpLink,
    remote: LinkAddr,
  ) -> Result<usize> {
    let link_rc = Rc::new(link);
    let path_stop = Rc::new(AbortSource::new());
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
      entry.set_attached_stop(path_id, Some(Rc::clone(&path_stop)));
      MuxInner::enqueue_dirty_locked(session_id, entry, &self.inner.dirty_q);
      (path_id, map_idx, Rc::clone(&entry.session_stop))
    };
    self.inner.wake();
    let ctx = SessionUdpCtx {
      inner: Rc::clone(&self.inner),
      sess_stop,
      path_stop,
      sid: session_id,
      map_idx,
      default_path_id: path_id,
      link_rc,
    };
    spawn_local(async move {
      spawn_mux_session_udp_rx(ctx).await;
    })
    .detach();
    Ok(path_id)
  }

  /// Force-removes a session (for disconnect timeout cleanup).
  pub fn unregister(&self, session_id: u64) -> bool {
    let removed = self.inner.entry_map.borrow_mut().remove(&session_id);
    if let Some(entry) = removed {
      self.inner.cleanup_entry(entry, true);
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
      spawn_local(async move {
        let (_, _ret) = link.send_to(&dst, page).await;
      })
      .detach();
    }
    Ok(())
  }
}

/// Dials a remote [`HioMpMux`] shared TCP fallback listener and authenticates via `key`.
pub async fn dial_mux_tcp(
  addr: SocketAddr,
  key: ObfsKey,
  dur: Duration,
) -> Result<ObfsLink<TcpLink, SlabPage>> {
  let sid = key.session_id();
  let mut req = [0u8; MUX_ATTACH_FRAME_LEN];
  req[..4].copy_from_slice(&MUX_TCP_ATTACH_MAGIC);
  req[4..12].copy_from_slice(&sid.to_le_bytes());

  timeout(dur, async move {
    let tcp = TcpLink::connect(addr, LinkId(0))
      .await
      .map_err(|e| Error::Io(IoError::other(e)))?;
    let obfs = ObfsLink::new(tcp, key, true);
    let pool = LocalSlabPool::new(2);
    let mut tx_page = pool.take_for(64).ok_or(Error::NoPath)?;
    tx_page.copy_from(&req);
    let remote = obfs.inner().remote_addr();
    let (send_res, _) = obfs.send_to(remote, tx_page).await;
    send_res.map_err(|e| Error::Io(IoError::other(e)))?;

    let rx_page = pool.take_for(64).ok_or(Error::NoPath)?;
    let (rx_res, got_page) = obfs.recv_from(rx_page).await;
    let (n, _) = rx_res.map_err(|e| Error::Io(IoError::other(e)))?;
    let Some(ack) = got_page.as_slice().get(..n) else {
      return Err(Error::Handshake);
    };
    if ack.len() != MUX_ATTACH_FRAME_LEN
      || ack[..4] != MUX_TCP_ATTACH_ACK
      || ack[4..12] != sid.to_le_bytes()
    {
      return Err(Error::Handshake);
    }
    Ok(obfs)
  })
  .await
  .map_err(|_| Error::Handshake)?
}
