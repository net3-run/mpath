use std::{
  cell::RefCell,
  collections::VecDeque,
  future::{Future, poll_fn},
  io::Error as IoError,
  net::SocketAddr,
  pin::pin,
  rc::Rc,
  task::{Context, Poll, Waker},
  time::{Duration, Instant},
};

use aok::{OK, Void};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult,
};
use mpath_nat::NatType;
use mpath_punch::{
  Candidate, CtlPunchSignal, DualFamily, DualStackProfile, Error, GlareRole, NoopSignal,
  PUNCH_PKT_LEN, PunchBackoff, PunchBlacklist, PunchContext, PunchCoordinator, PunchHost,
  PunchLane, PunchMethod, PunchPacket, PunchProbeKind, PunchProfile, PunchStrategy, PunchedPath,
  SymPunchLock, UdpProbeCfg, build_family_dst_li, exchange_dual_profile, probe_udp_link_li,
  resolve_glare, same_ip_family, select_punch_method,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => panic!("unexpected pending future in unit test"),
  }
}

struct ChanQueue {
  msg_li: VecDeque<ControlMsg>,
  waker: Option<Waker>,
}

struct MockChan {
  remote: PeerEndpoint,
  tx: Rc<RefCell<ChanQueue>>,
  rx: Rc<RefCell<ChanQueue>>,
}

impl ControlChannel for MockChan {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
    let waker = {
      let mut q = self.tx.borrow_mut();
      q.msg_li.push_back(msg.clone());
      q.waker.take()
    };
    if let Some(w) = waker {
      w.wake();
    }
    Ok(())
  }

  async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
    poll_fn(|cx| {
      let mut q = self.rx.borrow_mut();
      if let Some(msg) = q.msg_li.pop_front() {
        Poll::Ready(Ok(msg))
      } else {
        q.waker = Some(cx.waker().clone());
        Poll::Pending
      }
    })
    .await
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    Ok(())
  }
}

struct DummyLink {
  meta: LinkMeta,
}

impl AsyncLink<Vec<u8>> for DummyLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: Vec<u8>) -> (LinkResult<usize>, Vec<u8>) {
    (Ok(buf.len()), buf)
  }

  async fn recv_from(&self, buf: Vec<u8>) -> (LinkResult<(usize, LinkAddr)>, Vec<u8>) {
    (Err(LinkError::Closed), buf)
  }
}

struct DummyHost {
  now: Rc<RefCell<Instant>>,
}

impl PunchHost for DummyHost {
  type Buf = Vec<u8>;
  type Link = DummyLink;

  fn alloc_buf(&self) -> Vec<u8> {
    Vec::with_capacity(128)
  }

  async fn bind_udp(&self, local: &LinkAddr) -> mpath_punch::Result<Self::Link> {
    Ok(DummyLink {
      meta: LinkMeta {
        id: LinkId(0),
        kind: local.kind,
        caps: LinkCaps::NONE,
        mtu: 1472,
        gso_max_seg: 1,
        local: *local,
      },
    })
  }

  async fn bind_udp_pool(
    &self,
    local: &LinkAddr,
    cnt: usize,
  ) -> mpath_punch::Result<Vec<Self::Link>> {
    let mut li = Vec::with_capacity(cnt);
    for idx in 0..cnt {
      li.push(DummyLink {
        meta: LinkMeta {
          id: LinkId(idx as u32),
          kind: local.kind,
          caps: LinkCaps::NONE,
          mtu: 1472,
          gso_max_seg: 1,
          local: *local,
        },
      });
    }
    Ok(li)
  }

  async fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    _remote: &LinkAddr,
    _timeout: Duration,
  ) -> mpath_punch::Result<Self::Link> {
    Ok(DummyLink {
      meta: LinkMeta {
        id: LinkId(0),
        kind: LinkKind::TcpV4,
        caps: LinkCaps::RELIABLE_STREAM,
        mtu: 1460,
        gso_max_seg: 1,
        local: *local,
      },
    })
  }

  async fn sleep(&self, dur: Duration) {
    let mut rem = (dur.as_millis() / 25).clamp(1, 2) as u8;
    poll_fn(|_| {
      if rem == 0 {
        *self.now.borrow_mut() += dur;
        Poll::Ready(())
      } else {
        rem -= 1;
        Poll::Pending
      }
    })
    .await;
  }

  fn now(&self) -> Instant {
    *self.now.borrow()
  }
}

struct FailStrategy(PunchMethod);

impl PunchStrategy<DummyHost> for FailStrategy {
  fn method(&self) -> PunchMethod {
    self.0
  }

  fn signal_range(&self) -> (u16, u16) {
    (0x0200, 0x02FF)
  }

  async fn initiate<S: mpath_punch::PunchSignal>(
    &self,
    _ctx: &PunchContext<'_, DummyHost, S>,
  ) -> mpath_punch::Result<Vec<PunchedPath<DummyLink>>> {
    Err(Error::Timeout)
  }

  async fn respond<S: mpath_punch::PunchSignal>(
    &self,
    ctx: &PunchContext<'_, DummyHost, S>,
  ) -> mpath_punch::Result<Vec<PunchedPath<DummyLink>>> {
    let link = ctx.host.bind_udp(&ctx.default_udp_bind()).await?;
    Ok(vec![PunchedPath {
      link,
      remote: ctx.remote.candidate_li[0].addr,
      rtt: Duration::from_millis(5),
    }])
  }
}

#[test]
fn nat_matrix_and_packet_verify() -> Void {
  assert_eq!(
    select_punch_method(NatType::OpenInternet, NatType::OpenInternet),
    PunchMethod::Direct
  );
  assert_eq!(
    select_punch_method(NatType::FullCone, NatType::PortRestricted),
    PunchMethod::Cone
  );
  assert_eq!(
    select_punch_method(NatType::SymmetricEasyInc, NatType::PortRestricted),
    PunchMethod::SymToCone
  );
  assert_eq!(
    select_punch_method(NatType::SymmetricEasyInc, NatType::SymmetricEasyDec),
    PunchMethod::BothEasySym
  );
  assert_eq!(
    select_punch_method(NatType::Symmetric, NatType::Symmetric),
    PunchMethod::RelayOnly
  );

  let ping = PunchPacket::ping(0xCAFE_BABE, 0x1234, 9);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  assert_eq!(ping.encode_to(&mut raw)?, PUNCH_PKT_LEN);
  let back = PunchPacket::decode_verify(&raw)?;
  assert_eq!(back, ping);
  assert_eq!(back.pong(0x9999).kind, PunchProbeKind::Pong);

  let mut tampered = raw;
  tampered[15] ^= 1;
  assert!(matches!(
    PunchPacket::decode_verify(&tampered),
    Err(Error::PacketChecksum)
  ));

  assert_eq!(resolve_glare(20, 10), Some(GlareRole::Initiator));
  assert_eq!(resolve_glare(10, 20), Some(GlareRole::Responder));
  assert_eq!(resolve_glare(10, 10), None);
  OK
}

#[test]
fn coordinator_glare_backoff_blacklist_and_sym_lock() -> Void {
  let q_ab = Rc::new(RefCell::new(ChanQueue {
    msg_li: VecDeque::new(),
    waker: None,
  }));
  let q_ba = Rc::new(RefCell::new(ChanQueue {
    msg_li: VecDeque::new(),
    waker: None,
  }));
  let ch_a = MockChan {
    remote: PeerEndpoint::direct(b"b"),
    tx: Rc::clone(&q_ab),
    rx: Rc::clone(&q_ba),
  };
  let ch_b = MockChan {
    remote: PeerEndpoint::direct(b"a"),
    tx: q_ba,
    rx: q_ab,
  };
  let sig_a = CtlPunchSignal::new(&ch_a);
  let sig_b = CtlPunchSignal::new(&ch_b);

  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[198, 51, 100, 1]);
  addr.port_hint = 40000;

  let prof_a = PunchProfile::new(
    NatType::FullCone,
    0,
    900,
    vec![Candidate {
      addr,
      priority: 100,
      reflexive: true,
    }],
  );
  let prof_b = PunchProfile::new(
    NatType::PortRestricted,
    0,
    500,
    vec![Candidate {
      addr,
      priority: 100,
      reflexive: true,
    }],
  );

  // Encode/Decode PunchProfile roundtrip check.
  let mut enc = [0u8; 512];
  let n = {
    let mut w = Writer::new(&mut enc);
    prof_a.encode(&mut w)?;
    w.position()
  };
  assert_eq!(PunchProfile::decode(&mut Reader::new(&enc[..n]))?, prof_a);

  // Simultaneous negotiation breaks glare cleanly.
  let mut neg_a = pin!(PunchCoordinator::negotiate(&sig_a, &prof_a, 1));
  let mut neg_b = pin!(PunchCoordinator::negotiate(&sig_b, &prof_b, 2));
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  // First send on A so B receives A's profile after B sends; simple step-by-step poll:
  assert!(neg_a.as_mut().poll(&mut cx).is_pending());
  let (seen_a_on_b, method_b, role_b) = match neg_b.as_mut().poll(&mut cx) {
    Poll::Ready(res) => res?,
    Poll::Pending => panic!("B should complete once A sent"),
  };
  let (seen_b_on_a, method_a, role_a) = match neg_a.as_mut().poll(&mut cx) {
    Poll::Ready(res) => res?,
    Poll::Pending => panic!("A should complete once B sent"),
  };
  assert_eq!(seen_a_on_b, prof_a);
  assert_eq!(seen_b_on_a, prof_b);
  assert_eq!(method_a, PunchMethod::Cone);
  assert_eq!(method_b, PunchMethod::Cone);
  assert_eq!(role_a, GlareRole::Initiator);
  assert_eq!(role_b, GlareRole::Responder);

  let now = Rc::new(RefCell::new(Instant::now()));
  let host = DummyHost {
    now: Rc::clone(&now),
  };
  let mut coord = PunchCoordinator::new();
  coord.blacklist_after_fail = 2;

  // Backoff + blacklist after consecutive failures.
  let ctx = PunchContext::new(
    &host,
    &sig_a,
    1,
    &prof_a,
    &prof_b,
    Duration::from_millis(50),
  );
  let err1 = block_ready(coord.run_strategy(
    7,
    GlareRole::Initiator,
    &ctx,
    &FailStrategy(PunchMethod::Cone),
  ));
  assert!(matches!(err1, Err(Error::Timeout)));
  let err_bo = block_ready(coord.run_strategy(
    7,
    GlareRole::Initiator,
    &ctx,
    &FailStrategy(PunchMethod::Cone),
  ));
  assert!(matches!(err_bo, Err(Error::BackoffActive)));

  *now.borrow_mut() += Duration::from_secs(2);
  let err2 = block_ready(coord.run_strategy(
    7,
    GlareRole::Initiator,
    &ctx,
    &FailStrategy(PunchMethod::Cone),
  ));
  assert!(matches!(err2, Err(Error::Timeout)));
  let err_bl = block_ready(coord.run_strategy(
    7,
    GlareRole::Initiator,
    &ctx,
    &FailStrategy(PunchMethod::Cone),
  ));
  assert!(matches!(err_bl, Err(Error::Blacklisted)));

  // SymPunchLock serializes acquisition until drop, and cancelling a woken waiter
  // still passes the baton to the next queued waiter.
  let sym = SymPunchLock::new();
  let g1 = block_ready(sym.acquire());
  let mut f2 = Box::pin(sym.acquire());
  let mut f3 = pin!(sym.acquire());
  assert!(f2.as_mut().poll(&mut cx).is_pending());
  assert!(f3.as_mut().poll(&mut cx).is_pending());
  drop(g1);
  drop(f2);
  let g3 = match f3.as_mut().poll(&mut cx) {
    Poll::Ready(guard) => guard,
    Poll::Pending => panic!("f3 should acquire after woken f2 is cancelled"),
  };
  drop(g3);

  // PunchBackoff clamps cap >= clamped_base and handles Duration::MAX without panicking.
  let mut bl = PunchBlacklist::new();
  bl.ban(1, Duration::from_secs(5), *now.borrow());
  assert!(bl.is_banned(1, *now.borrow()));
  bl.ban(2, Duration::MAX, *now.borrow());
  assert!(bl.is_banned(2, *now.borrow()));

  let mut bo_small = PunchBackoff::new(
    Duration::from_millis(1),
    Duration::from_millis(5),
    *now.borrow(),
  );
  bo_small.record_fail(*now.borrow());
  assert!(!bo_small.allow(*now.borrow() + Duration::from_millis(40)));
  assert!(bo_small.allow(*now.borrow() + Duration::from_millis(50)));

  let mut bo = PunchBackoff::new(
    Duration::from_secs(1),
    Duration::from_secs(4),
    *now.borrow(),
  );
  assert!(bo.allow(*now.borrow()));
  bo.record_fail(*now.borrow());
  assert!(!bo.allow(*now.borrow()));

  let mut bo_max = PunchBackoff::new(Duration::MAX, Duration::MAX, *now.borrow());
  bo_max.record_fail(*now.borrow());

  // probe_udp_link_li disarms permanently closed links instead of busy-looping.
  let closed_host = DummyHost {
    now: Rc::clone(&now),
  };
  let mut closed_li = vec![block_ready(closed_host.bind_udp(&addr))?];
  let closed_res = block_ready(probe_udp_link_li(
    &ctx,
    &mut closed_li,
    &[addr],
    UdpProbeCfg::default(),
  ));
  assert!(matches!(closed_res, Err(Error::Timeout)));
  OK
}

type PacketQueue = Rc<RefCell<VecDeque<(Vec<u8>, LinkAddr)>>>;

struct PairedLink {
  meta: LinkMeta,
  tx_q: PacketQueue,
  rx_q: PacketQueue,
  tx_wake: Rc<RefCell<Option<Waker>>>,
  rx_wake: Rc<RefCell<Option<Waker>>>,
}

impl AsyncLink<Vec<u8>> for PairedLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, buf: Vec<u8>) -> (LinkResult<usize>, Vec<u8>) {
    if !same_ip_family(self.meta.local, *dst) {
      return (
        Err(LinkError::Io(IoError::from_raw_os_error(libc_einval()))),
        buf,
      );
    }
    let len = buf.len();
    self
      .tx_q
      .borrow_mut()
      .push_back((buf.clone(), self.meta.local));
    if let Some(w) = self.tx_wake.borrow_mut().take() {
      w.wake();
    }
    (Ok(len), buf)
  }

  async fn recv_from(&self, mut buf: Vec<u8>) -> (LinkResult<(usize, LinkAddr)>, Vec<u8>) {
    let rx_q = Rc::clone(&self.rx_q);
    let rx_wake = Rc::clone(&self.rx_wake);
    let (data, src) = poll_fn(|cx| {
      if let Some(pkt) = rx_q.borrow_mut().pop_front() {
        Poll::Ready(pkt)
      } else {
        *rx_wake.borrow_mut() = Some(cx.waker().clone());
        Poll::Pending
      }
    })
    .await;
    buf.clear();
    buf.extend_from_slice(&data);
    (Ok((data.len(), src)), buf)
  }
}

const fn libc_einval() -> i32 {
  22
}

struct PairedHost {
  now: Rc<RefCell<Instant>>,
}

impl PunchHost for PairedHost {
  type Buf = Vec<u8>;
  type Link = PairedLink;

  fn alloc_buf(&self) -> Vec<u8> {
    Vec::with_capacity(128)
  }

  async fn bind_udp(&self, _local: &LinkAddr) -> mpath_punch::Result<Self::Link> {
    Err(Error::NoCandidate)
  }

  async fn bind_udp_pool(
    &self,
    _local: &LinkAddr,
    _cnt: usize,
  ) -> mpath_punch::Result<Vec<Self::Link>> {
    Err(Error::NoCandidate)
  }

  async fn tcp_sim_open(
    &self,
    _local: &LinkAddr,
    _remote: &LinkAddr,
    _timeout: Duration,
  ) -> mpath_punch::Result<Self::Link> {
    Err(Error::NoCandidate)
  }

  async fn sleep(&self, dur: Duration) {
    let mut rem = (dur.as_millis() / 25).clamp(1, 2) as u8;
    poll_fn(|_| {
      if rem == 0 {
        *self.now.borrow_mut() += dur;
        Poll::Ready(())
      } else {
        rem -= 1;
        Poll::Pending
      }
    })
    .await;
  }

  fn now(&self) -> Instant {
    *self.now.borrow()
  }
}

fn paired_v4_link_pair(a: SocketAddr, b: SocketAddr) -> (PairedLink, PairedLink) {
  let la = LinkAddr::from_socket_addr(a);
  let lb = LinkAddr::from_socket_addr(b);
  let q_ab = Rc::new(RefCell::new(VecDeque::new()));
  let q_ba = Rc::new(RefCell::new(VecDeque::new()));
  let w_ab = Rc::new(RefCell::new(None));
  let w_ba = Rc::new(RefCell::new(None));
  let mk_meta = |id: u32, local: LinkAddr| LinkMeta {
    id: LinkId(id),
    kind: local.kind,
    caps: LinkCaps::NONE,
    mtu: 1472,
    gso_max_seg: 1,
    local,
  };
  (
    PairedLink {
      meta: mk_meta(0, la),
      tx_q: Rc::clone(&q_ab),
      rx_q: Rc::clone(&q_ba),
      tx_wake: Rc::clone(&w_ab),
      rx_wake: Rc::clone(&w_ba),
    },
    PairedLink {
      meta: mk_meta(1, lb),
      tx_q: q_ba,
      rx_q: q_ab,
      tx_wake: w_ba,
      rx_wake: w_ab,
    },
  )
}

#[test]
fn dual_stack_profile_codec_and_concurrent_split() -> Void {
  let v4_a = LinkAddr::from_socket_addr("66.94.126.189:40001".parse::<SocketAddr>()?);
  let v4_b = LinkAddr::from_socket_addr("113.80.29.254:40002".parse::<SocketAddr>()?);
  let v6_a = LinkAddr::from_socket_addr("[2605:a141:2288:4651::1]:40001".parse::<SocketAddr>()?);
  let v6_b = LinkAddr::from_socket_addr("[240e:3bc:1::2]:40002".parse::<SocketAddr>()?);

  assert!(same_ip_family(v4_a, v4_b));
  assert!(same_ip_family(v6_a, v6_b));
  assert!(!same_ip_family(v4_a, v6_a));

  let prof_v4 = PunchProfile::new(
    NatType::PortRestricted,
    0,
    2,
    vec![Candidate {
      addr: v4_a,
      priority: 120,
      reflexive: true,
    }],
  );
  let prof_v6 = PunchProfile::new(
    NatType::OpenInternet,
    0,
    2,
    vec![Candidate {
      addr: v6_a,
      priority: 130,
      reflexive: false,
    }],
  );

  assert_eq!(PunchLane::PublicV4.family(), DualFamily::V4);
  assert_eq!(PunchLane::PublicV6.family(), DualFamily::V6);
  assert!(PunchLane::PrivateV4.is_private());
  assert!(!PunchLane::PublicV6.is_private());

  for dual in [
    DualStackProfile {
      v4: Some(prof_v4.clone()),
      v6: Some(prof_v6.clone()),
      private_v4: Some(prof_v4.clone()),
      private_v6: Some(prof_v6.clone()),
    },
    DualStackProfile {
      v4: Some(prof_v4.clone()),
      v6: None,
      ..Default::default()
    },
    DualStackProfile {
      v4: None,
      v6: Some(prof_v6.clone()),
      ..Default::default()
    },
    DualStackProfile {
      v4: Some(prof_v4.clone()),
      v6: Some(prof_v6.clone()),
      private_v4: None,
      private_v6: Some(prof_v6.clone()),
    },
    DualStackProfile::default(),
  ] {
    let mut raw = [0u8; 512];
    let mut w = Writer::new(&mut raw);
    dual.encode(&mut w)?;
    let n = w.position();
    let mut r = Reader::new(&raw[..n]);
    let decoded = DualStackProfile::decode(&mut r)?;
    assert_eq!(decoded, dual);
  }

  // Verify build_family_dst_li handles BothEasySym stride prediction & SymToCone spray.
  let easy_local = PunchProfile::new(NatType::SymmetricEasyInc, 2, 2, Vec::new());
  let easy_remote = PunchProfile::new(
    NatType::SymmetricEasyInc,
    3,
    1,
    vec![Candidate {
      addr: v4_b,
      priority: 100,
      reflexive: true,
    }],
  );
  let (sym_dst_li, sym_tick) = build_family_dst_li(&easy_local, &easy_remote, 16, 4);
  assert_eq!(sym_tick, 1);
  assert_eq!(sym_dst_li.len(), 1);
  let mut expected_stride = v4_b;
  expected_stride.port_hint = 40002 + 3 * mpath_punch::DST_PORT_ROUND_CNT as u16;
  assert_eq!(sym_dst_li[0], expected_stride);

  let cone_local = PunchProfile::new(NatType::PortRestricted, 0, 2, Vec::new());
  let (spray_li, spray_tick) = build_family_dst_li(&cone_local, &easy_remote, 32, 4);
  assert_eq!(spray_tick, 32);
  assert!(spray_li.len() > 100);

  // Exchange DualStackProfile over MockChan without deadlocking.
  let qa = Rc::new(RefCell::new(ChanQueue {
    msg_li: VecDeque::new(),
    waker: None,
  }));
  let qb = Rc::new(RefCell::new(ChanQueue {
    msg_li: VecDeque::new(),
    waker: None,
  }));
  let chan_a = MockChan {
    remote: PeerEndpoint::direct(b"b"),
    tx: Rc::clone(&qa),
    rx: Rc::clone(&qb),
  };
  let chan_b = MockChan {
    remote: PeerEndpoint::direct(b"a"),
    tx: qb,
    rx: qa,
  };
  let local_dual = DualStackProfile {
    v4: Some(prof_v4.clone()),
    v6: Some(prof_v6.clone()),
    private_v4: Some(prof_v4.clone()),
    private_v6: Some(prof_v6.clone()),
  };
  let remote_dual = DualStackProfile {
    v4: Some(PunchProfile::new(
      NatType::FullCone,
      0,
      1,
      vec![Candidate {
        addr: v4_b,
        priority: 100,
        reflexive: true,
      }],
    )),
    v6: None,
    private_v4: None,
    private_v6: Some(PunchProfile::new(
      NatType::OpenInternet,
      0,
      1,
      vec![Candidate {
        addr: v6_b,
        priority: 110,
        reflexive: false,
      }],
    )),
  };
  let sig_a = CtlPunchSignal::new(&chan_a);
  let sig_b = CtlPunchSignal::new(&chan_b);
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  let mut fa = pin!(exchange_dual_profile(&sig_a, &local_dual, 1));
  let mut fb = pin!(exchange_dual_profile(&sig_b, &remote_dual, 1));
  let _ = fa.as_mut().poll(&mut cx);
  let got_a_on_b = match fb.as_mut().poll(&mut cx) {
    Poll::Ready(res) => res?,
    Poll::Pending => panic!("fb should decode peer dual profile"),
  };
  let got_b_on_a = match fa.as_mut().poll(&mut cx) {
    Poll::Ready(res) => res?,
    Poll::Pending => panic!("fa should decode peer dual profile"),
  };
  assert_eq!(got_a_on_b, local_dual);
  assert_eq!(got_b_on_a, remote_dual);

  // Concurrent paired V4 link punches cleanly under PairedHost + mixed dst filter (includes V6).
  let now = Rc::new(RefCell::new(Instant::now()));
  let host = PairedHost {
    now: Rc::clone(&now),
  };
  let (link_a, link_b) = paired_v4_link_pair(
    "66.94.126.189:40001".parse()?,
    "113.80.29.254:40002".parse()?,
  );
  let noop = NoopSignal;
  let rem_v4 = remote_dual.v4.as_ref().unwrap();
  let ctx_a = PunchContext::new(&host, &noop, 777, &prof_v4, rem_v4, Duration::from_secs(1));
  let ctx_b = PunchContext::new(&host, &noop, 777, rem_v4, &prof_v4, Duration::from_secs(1));
  let mut link_a_li = vec![link_a];
  let mut link_b_li = vec![link_b];
  // Mixed V6+V4 destination list must filter out V6 safely instead of returning EINVAL.
  let mixed_dst_a = vec![v6_b, v4_b];
  let mixed_dst_b = vec![v6_a, v4_a];
  let cfg = UdpProbeCfg::default();
  let mut pa = pin!(probe_udp_link_li(&ctx_a, &mut link_a_li, &mixed_dst_a, cfg));
  let mut pb = pin!(probe_udp_link_li(&ctx_b, &mut link_b_li, &mixed_dst_b, cfg));
  let mut done_a = None;
  let mut done_b = None;
  for _ in 0..32 {
    if done_a.is_none()
      && let Poll::Ready(res) = pa.as_mut().poll(&mut cx)
    {
      done_a = Some(res?);
    }
    if done_b.is_none()
      && let Poll::Ready(res) = pb.as_mut().poll(&mut cx)
    {
      done_b = Some(res?);
    }
    if let (Some(ok_a), Some(ok_b)) = (&done_a, &done_b) {
      assert_eq!(ok_a.len(), 1);
      assert_eq!(ok_b.len(), 1);
      return OK;
    }
  }
  panic!("paired dual-stack punch did not complete")
}
