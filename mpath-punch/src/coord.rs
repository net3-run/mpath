use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::Pin,
  rc::Rc,
  task::{Context, Poll, Waker},
  time::{Duration, Instant},
};

use ihash::HashMap;
use mpath_codec::{Decode, Encode};
use mpath_ctl::{ControlMsg, Error as CtlError, decode_payload, encode_payload_vec};
use mpath_link::{AsyncLink, LinkAddr, LinkKind, OwnedBuf};

use crate::{
  error::{Error, Result},
  host::{Either, PunchHost, PunchSignal, select2},
  packet::{PUNCH_PKT_LEN, PunchPacket, PunchProbeKind},
  policy::{PunchMethod, select_punch_method},
  profile::{MSG_PUNCH_PROFILE, PunchProfile},
};

/// Result of resolving simultaneous hole-punch initiation glare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GlareRole {
  Initiator = 0,
  Responder = 1,
}

/// Deterministic role tie-breaker when both peers initiate concurrently.
#[must_use]
pub const fn resolve_glare(local_nonce: u64, remote_nonce: u64) -> Option<GlareRole> {
  if local_nonce > remote_nonce {
    Some(GlareRole::Initiator)
  } else if local_nonce < remote_nonce {
    Some(GlareRole::Responder)
  } else {
    None
  }
}

/// Pushes `addr` into `li` only when not already present.
pub fn push_unique_addr(li: &mut Vec<LinkAddr>, addr: LinkAddr) {
  if !li.contains(&addr) {
    li.push(addr);
  }
}

/// Ready-to-use punched transport link handed zero-fd into `mpath-core`.
pub struct PunchedPath<L> {
  pub link: L,
  pub remote: LinkAddr,
  pub rtt: Duration,
}

struct SymLockInner {
  locked: bool,
  waiter_li: VecDeque<Waker>,
}

/// Single-threaded async mutex preventing overlapping symmetric port-scan floods.
#[derive(Clone)]
pub struct SymPunchLock {
  inner: Rc<RefCell<SymLockInner>>,
}

impl Default for SymPunchLock {
  fn default() -> Self {
    Self::new()
  }
}

impl SymPunchLock {
  #[must_use]
  pub fn new() -> Self {
    Self {
      inner: Rc::new(RefCell::new(SymLockInner {
        locked: false,
        waiter_li: VecDeque::new(),
      })),
    }
  }

  /// Acquires exclusive permission for symmetric NAT port sweeps.
  pub fn acquire(&self) -> impl Future<Output = SymPunchGuard> + '_ {
    SymLockFut { lock: self }
  }
}

struct SymLockFut<'a> {
  lock: &'a SymPunchLock,
}

impl Future for SymLockFut<'_> {
  type Output = SymPunchGuard;

  fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
    let mut inner = self.lock.inner.borrow_mut();
    if !inner.locked {
      inner.locked = true;
      return Poll::Ready(SymPunchGuard {
        inner: Rc::clone(&self.lock.inner),
      });
    }
    let waker = cx.waker();
    if !inner.waiter_li.iter().any(|w| w.will_wake(waker)) {
      inner.waiter_li.push_back(waker.clone());
    }
    Poll::Pending
  }
}

/// RAII release guard returned by [`SymPunchLock::acquire`].
pub struct SymPunchGuard {
  inner: Rc<RefCell<SymLockInner>>,
}

impl Drop for SymPunchGuard {
  fn drop(&mut self) {
    let waiter = {
      let mut inner = self.inner.borrow_mut();
      inner.locked = false;
      inner.waiter_li.pop_front()
    };
    if let Some(waker) = waiter {
      waker.wake();
    }
  }
}

/// Exponential backoff state tracked per remote peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PunchBackoff {
  pub fail_cnt: u32,
  pub next_try: Instant,
  base: Duration,
  cap: Duration,
}

impl PunchBackoff {
  #[must_use]
  pub fn new(base: Duration, cap: Duration, now: Instant) -> Self {
    Self {
      fail_cnt: 0,
      next_try: now,
      base: base.max(Duration::from_millis(50)),
      cap: cap.max(base),
    }
  }

  #[must_use]
  pub fn allow(&self, now: Instant) -> bool {
    now >= self.next_try
  }

  pub fn record_fail(&mut self, now: Instant) {
    let shift = self.fail_cnt.min(16);
    let wait = self.base.saturating_mul(1u32 << shift).min(self.cap);
    self.fail_cnt = self.fail_cnt.saturating_add(1);
    self.next_try = now + wait;
  }

  pub fn record_ok(&mut self, now: Instant) {
    self.fail_cnt = 0;
    self.next_try = now;
  }
}

/// Temporary cooldown blacklist preventing rapid punch retries against hopeless peers.
#[derive(Clone, Debug, Default)]
pub struct PunchBlacklist {
  until_of: HashMap<u64, Instant>,
}

impl PunchBlacklist {
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  pub fn ban(&mut self, peer_key: u64, ttl: Duration, now: Instant) {
    self.until_of.insert(peer_key, now + ttl);
  }

  #[must_use]
  pub fn is_banned(&self, peer_key: u64, now: Instant) -> bool {
    self
      .until_of
      .get(&peer_key)
      .is_some_and(|&until| now < until)
  }

  pub fn clear(&mut self, peer_key: u64) {
    self.until_of.remove(&peer_key);
  }

  pub fn prune(&mut self, now: Instant) {
    self.until_of.retain(|_, until| *until > now);
  }
}

/// Execution context passed to pluggable [`PunchStrategy`] implementations.
pub struct PunchContext<'a, H: PunchHost, S: PunchSignal> {
  pub host: &'a H,
  pub signal: &'a S,
  pub session_token: u64,
  pub local: &'a PunchProfile,
  pub remote: &'a PunchProfile,
  pub timeout: Duration,
}

impl<'a, H: PunchHost, S: PunchSignal> PunchContext<'a, H, S> {
  #[must_use]
  pub fn new(
    host: &'a H,
    signal: &'a S,
    session_token: u64,
    local: &'a PunchProfile,
    remote: &'a PunchProfile,
    timeout: Duration,
  ) -> Self {
    Self {
      host,
      signal,
      session_token,
      local,
      remote,
      timeout,
    }
  }

  /// Writes a 32-byte [`PunchPacket`] into an existing reusable [`PunchHost::Buf`].
  pub fn fill_probe_buf(&self, buf: &mut H::Buf, pkt: &PunchPacket) -> Result<()> {
    let mut raw = [0u8; PUNCH_PKT_LEN];
    pkt.encode_to(&mut raw)?;
    buf.copy_from(&raw);
    Ok(())
  }

  /// Parses an incoming datagram if it carries a valid probe matching `session_token`.
  #[must_use]
  pub fn match_probe(&self, data: &[u8], kind: Option<PunchProbeKind>) -> Option<PunchPacket> {
    let pkt = PunchPacket::decode_verify(data).ok()?;
    if pkt.session_token != self.session_token {
      return None;
    }
    if let Some(expected) = kind
      && pkt.kind != expected
    {
      return None;
    }
    Some(pkt)
  }

  /// Unspecified local UDP bind address matching the remote candidate address family.
  #[must_use]
  pub fn default_udp_bind(&self) -> LinkAddr {
    let is_v6 = self
      .remote
      .candidate_li
      .iter()
      .any(|c| c.addr.kind == LinkKind::UdpV6 || c.addr.kind == LinkKind::TcpV6);
    if is_v6 {
      LinkAddr::unspec(LinkKind::UdpV6)
    } else {
      LinkAddr::unspec(LinkKind::UdpV4)
    }
  }

  /// Collects unique local/reflected UDP addresses from `link_li` and `self.local.candidate_li`.
  pub fn collect_local_udp_addr_li(
    &self,
    link_li: &[H::Link],
    prefer_local_cand: bool,
    cap: usize,
  ) -> Vec<LinkAddr> {
    let mut out = Vec::new();
    let is_specified = |addr: &LinkAddr| {
      !addr
        .to_socket_addr()
        .is_ok_and(|sa| sa.ip().is_unspecified())
    };
    if prefer_local_cand {
      for cand in &self.local.candidate_li {
        if out.len() >= cap {
          break;
        }
        if cand.reflexive && cand.addr.kind.is_udp() && is_specified(&cand.addr) {
          push_unique_addr(&mut out, cand.addr);
        }
      }
    }
    for link in link_li {
      if out.len() >= cap {
        break;
      }
      if let Some(ext) = self.host.reflected_addr(link) {
        if !prefer_local_cand || is_specified(&ext) {
          push_unique_addr(&mut out, ext);
        }
      } else {
        let local = link.meta().local;
        if local.port_hint != 0 && (!prefer_local_cand || is_specified(&local)) {
          push_unique_addr(&mut out, local);
        }
      }
    }
    if out.is_empty() {
      if prefer_local_cand {
        for link in link_li {
          if out.len() >= cap {
            break;
          }
          let local = link.meta().local;
          if local.port_hint != 0 {
            push_unique_addr(&mut out, local);
          }
        }
      } else {
        for cand in &self.local.candidate_li {
          if out.len() >= cap {
            break;
          }
          if cand.addr.kind.is_udp() && cand.reflexive {
            push_unique_addr(&mut out, cand.addr);
          }
        }
      }
    }
    out
  }
}

/// Encodes and transmits one hole-punch control message over `ctx.signal`.
pub async fn send_ctl_encode<H: PunchHost, S: PunchSignal, Tx: Encode>(
  ctx: &PunchContext<'_, H, S>,
  kind: u16,
  req_id: u32,
  payload: &Tx,
) -> Result<()> {
  let bytes = encode_payload_vec(payload)?;
  ctx
    .signal
    .send_msg(&ControlMsg::new(kind, req_id, bytes))
    .await
}

/// Receives and decodes one hole-punch control message bounded by `ctx.timeout`.
pub async fn recv_ctl_decode<H: PunchHost, S: PunchSignal, Rx: for<'de> Decode<'de>>(
  ctx: &PunchContext<'_, H, S>,
  expected_kind: u16,
) -> Result<(u32, Rx)> {
  let msg = match select2(ctx.signal.recv_msg(), ctx.host.sleep(ctx.timeout)).await {
    Either::Left(res) => res?,
    Either::Right(()) => return Err(Error::Timeout),
  };
  if msg.kind != expected_kind {
    return Err(Error::Ctl(CtlError::UnexpectedKind {
      expected: expected_kind,
      got: msg.kind,
    }));
  }
  let val = decode_payload(&msg.payload)?;
  Ok((msg.req_id, val))
}

/// Pluggable symmetric hole-punching strategy invoked identically on real
/// `compio` sockets and deterministic simulation hosts.
pub trait PunchStrategy<H: PunchHost> {
  fn method(&self) -> PunchMethod;
  fn signal_range(&self) -> (u16, u16);

  fn initiate<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> impl Future<Output = Result<Vec<PunchedPath<H::Link>>>>;

  fn respond<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> impl Future<Output = Result<Vec<PunchedPath<H::Link>>>>;
}

#[derive(Default)]
struct CoordState {
  backoff_of: HashMap<u64, PunchBackoff>,
  blacklist: PunchBlacklist,
}

/// Coordinates NAT profile exchange, glare tie-break, single-flight symmetric
/// lock, exponential backoff, blacklisting, and strategy dispatch.
pub struct PunchCoordinator {
  pub sym_lock: SymPunchLock,
  state: RefCell<CoordState>,
  pub backoff_base: Duration,
  pub backoff_cap: Duration,
  pub blacklist_after_fail: u32,
  pub blacklist_ttl: Duration,
}

impl Default for PunchCoordinator {
  fn default() -> Self {
    Self::new()
  }
}

impl PunchCoordinator {
  #[must_use]
  pub fn new() -> Self {
    Self {
      sym_lock: SymPunchLock::new(),
      state: RefCell::new(CoordState::default()),
      backoff_base: Duration::from_secs(1),
      backoff_cap: Duration::from_secs(60),
      blacklist_after_fail: 4,
      blacklist_ttl: Duration::from_secs(180),
    }
  }

  /// Exchanges [`PunchProfile`] frames over `signal`, breaks simultaneous glare
  /// via `local.nonce > remote.nonce`, and selects the traversal method.
  pub async fn negotiate<S: PunchSignal>(
    signal: &S,
    local: &PunchProfile,
    req_id: u32,
  ) -> Result<(PunchProfile, PunchMethod, GlareRole)> {
    let payload = encode_payload_vec(local)?;
    let msg = ControlMsg::new(MSG_PUNCH_PROFILE, req_id, payload);
    signal.send_msg(&msg).await?;
    let reply = signal.recv_msg().await?;
    if reply.kind != MSG_PUNCH_PROFILE {
      return Err(Error::Ctl(CtlError::UnexpectedKind {
        expected: MSG_PUNCH_PROFILE,
        got: reply.kind,
      }));
    }
    let remote: PunchProfile = decode_payload(&reply.payload)?;
    let role = resolve_glare(local.nonce, remote.nonce).ok_or(Error::GlareYielded)?;
    let method = select_punch_method(local.nat, remote.nat);
    Ok((remote, method, role))
  }

  /// Runs the selected [`PunchStrategy`] guarded by blacklist, backoff, and `SymPunchLock`.
  /// Takes `&self` so concurrent hole punches against distinct peers never alias `&mut self`.
  pub async fn run_strategy<H, S, P>(
    &self,
    peer_key: u64,
    role: GlareRole,
    ctx: &PunchContext<'_, H, S>,
    strategy: &P,
  ) -> Result<Vec<PunchedPath<H::Link>>>
  where
    H: PunchHost,
    S: PunchSignal,
    P: PunchStrategy<H>,
  {
    let now = ctx.host.now();
    {
      let state = self.state.borrow();
      if state.blacklist.is_banned(peer_key, now) {
        return Err(Error::Blacklisted);
      }
      if let Some(backoff) = state.backoff_of.get(&peer_key)
        && !backoff.allow(now)
      {
        return Err(Error::BackoffActive);
      }
    }

    let _sym_guard = match strategy.method() {
      PunchMethod::SymToCone | PunchMethod::BothEasySym => Some(self.sym_lock.acquire().await),
      _ => None,
    };

    let outcome = match role {
      GlareRole::Initiator => strategy.initiate(ctx).await,
      GlareRole::Responder => strategy.respond(ctx).await,
    };

    let done_at = ctx.host.now();
    match outcome {
      Ok(path_li) if !path_li.is_empty() => {
        let mut state = self.state.borrow_mut();
        if let Some(b) = state.backoff_of.get_mut(&peer_key) {
          b.record_ok(done_at);
        }
        state.blacklist.clear(peer_key);
        Ok(path_li)
      }
      Ok(_) => {
        self.record_failure(peer_key, done_at);
        Err(Error::Timeout)
      }
      Err(err) => {
        self.record_failure(peer_key, done_at);
        Err(err)
      }
    }
  }

  fn record_failure(&self, peer_key: u64, now: Instant) {
    let mut state = self.state.borrow_mut();
    let entry = state
      .backoff_of
      .entry(peer_key)
      .or_insert_with(|| PunchBackoff::new(self.backoff_base, self.backoff_cap, now));
    entry.record_fail(now);
    let reached = entry.fail_cnt >= self.blacklist_after_fail;
    if reached {
      state.blacklist.ban(peer_key, self.blacklist_ttl, now);
    }
  }
}
