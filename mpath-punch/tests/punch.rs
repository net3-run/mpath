use std::{
  cell::RefCell,
  collections::VecDeque,
  future::{Future, poll_fn},
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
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
  Candidate, CtlPunchSignal, Error, GlareRole, PUNCH_PKT_LEN, PunchBackoff, PunchBlacklist,
  PunchContext, PunchCoordinator, PunchHost, PunchMethod, PunchPacket, PunchProbeKind,
  PunchProfile, PunchStrategy, PunchedPath, SymPunchLock, resolve_glare, select_punch_method,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: no-op vtable never dereferences its data pointer.
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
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
    *self.now.borrow_mut() += dur;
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
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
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

  // SymPunchLock serializes acquisition until drop.
  let sym = SymPunchLock::new();
  let g1 = block_ready(sym.acquire());
  let mut f2 = pin!(sym.acquire());
  assert!(f2.as_mut().poll(&mut cx).is_pending());
  drop(g1);
  assert!(f2.as_mut().poll(&mut cx).is_ready());

  // Unused-type smoke checks for PunchBackoff / PunchBlacklist direct APIs.
  let mut bl = PunchBlacklist::new();
  bl.ban(1, Duration::from_secs(5), *now.borrow());
  assert!(bl.is_banned(1, *now.borrow()));
  let mut bo = PunchBackoff::new(
    Duration::from_secs(1),
    Duration::from_secs(4),
    *now.borrow(),
  );
  assert!(bo.allow(*now.borrow()));
  bo.record_fail(*now.borrow());
  assert!(!bo.allow(*now.borrow()));
  OK
}
