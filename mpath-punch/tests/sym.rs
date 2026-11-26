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
use mpath_ctl::ControlMsg;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult,
};
use mpath_nat::NatType;
use mpath_punch::{
  Candidate, Error, PortSpray, PunchContext, PunchHost, PunchMethod, PunchProfile, PunchSignal,
  PunchStrategy, SymPuncher, build_family_dst_li,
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

fn drive_pair<A: Future, B: Future>(
  bus: &Rc<RefCell<EasySymBus>>,
  a: A,
  b: B,
) -> (A::Output, B::Output) {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut a = pin!(a);
  let mut b = pin!(b);
  let mut out_a = None;
  let mut out_b = None;
  for _ in 0..400 {
    if out_a.is_none()
      && let Poll::Ready(res) = a.as_mut().poll(&mut cx)
    {
      out_a = Some(res);
    }
    if out_b.is_none()
      && let Poll::Ready(res) = b.as_mut().poll(&mut cx)
    {
      out_b = Some(res);
    }
    if let (Some(_), Some(_)) = (&out_a, &out_b)
      && let (Some(a_res), Some(b_res)) = (out_a.take(), out_b.take())
    {
      return (a_res, b_res);
    }
    let mut b_ref = bus.borrow_mut();
    if let Some(next) = b_ref.wake_li.drain(..).min()
      && next > b_ref.now
    {
      b_ref.now = next;
    }
  }
  panic!("sym punch futures did not settle")
}

struct ChanPair {
  a_to_b: RefCell<VecDeque<ControlMsg>>,
  b_to_a: RefCell<VecDeque<ControlMsg>>,
}

struct PipeSig {
  pair: Rc<ChanPair>,
  is_a: bool,
}

impl PunchSignal for PipeSig {
  async fn send_msg(&self, msg: &ControlMsg) -> mpath_punch::Result<()> {
    let q = if self.is_a {
      &self.pair.a_to_b
    } else {
      &self.pair.b_to_a
    };
    q.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv_msg(&self) -> mpath_punch::Result<ControlMsg> {
    poll_fn(|_| {
      let q = if self.is_a {
        &self.pair.b_to_a
      } else {
        &self.pair.a_to_b
      };
      if let Some(msg) = q.borrow_mut().pop_front() {
        Poll::Ready(Ok(msg))
      } else {
        Poll::Pending
      }
    })
    .await
  }
}

type InboxList = Vec<(LinkAddr, VecDeque<(LinkAddr, Vec<u8>)>)>;

struct EasySymBus {
  now: Instant,
  inbox_li: InboxList,
  wake_li: Vec<Instant>,
}

struct SymLink {
  bus: Rc<RefCell<EasySymBus>>,
  slot: usize,
  meta: LinkMeta,
}

impl AsyncLink<Vec<u8>> for SymLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, buf: Vec<u8>) -> (LinkResult<usize>, Vec<u8>) {
    let mut bus = self.bus.borrow_mut();
    let src = self.meta.local;
    if let Some((_, q)) = bus.inbox_li.iter_mut().find(|(addr, _)| *addr == *dst) {
      q.push_back((src, buf.clone()));
    }
    (Ok(buf.len()), buf)
  }

  async fn recv_from(&self, mut buf: Vec<u8>) -> (LinkResult<(usize, LinkAddr)>, Vec<u8>) {
    let pkt = poll_fn(|_| {
      let mut bus = self.bus.borrow_mut();
      if let Some(item) = bus.inbox_li[self.slot].1.pop_front() {
        Poll::Ready(Ok(item))
      } else {
        Poll::Pending
      }
    })
    .await;
    match pkt {
      Ok((src, data)) => {
        buf.clear();
        buf.extend_from_slice(&data);
        (Ok((data.len(), src)), buf)
      }
      Err(err) => (Err(err), buf),
    }
  }
}

struct EasySymHost {
  bus: Rc<RefCell<EasySymBus>>,
  ip: [u8; 4],
  next_port: RefCell<u16>,
}

impl PunchHost for EasySymHost {
  type Buf = Vec<u8>;
  type Link = SymLink;

  fn alloc_buf(&self) -> Vec<u8> {
    Vec::with_capacity(128)
  }

  async fn bind_udp(&self, _local: &LinkAddr) -> mpath_punch::Result<Self::Link> {
    let mut p = self.next_port.borrow_mut();
    let port = *p;
    *p += 2;
    let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
    addr.ip[12..16].copy_from_slice(&self.ip);
    addr.port_hint = port;
    let mut bus = self.bus.borrow_mut();
    let slot = bus.inbox_li.len();
    bus.inbox_li.push((addr, VecDeque::new()));
    Ok(SymLink {
      bus: Rc::clone(&self.bus),
      slot,
      meta: LinkMeta {
        id: LinkId(slot as u32),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::NONE,
        mtu: 1472,
        gso_max_seg: 1,
        local: addr,
      },
    })
  }

  async fn bind_udp_pool(
    &self,
    local: &LinkAddr,
    cnt: usize,
  ) -> mpath_punch::Result<Vec<Self::Link>> {
    let mut li = Vec::with_capacity(cnt);
    for _ in 0..cnt {
      li.push(self.bind_udp(local).await?);
    }
    Ok(li)
  }

  async fn tcp_sim_open(
    &self,
    _local: &LinkAddr,
    _remote: &LinkAddr,
    _timeout: Duration,
  ) -> mpath_punch::Result<Self::Link> {
    Err(Error::Link(LinkError::Unsupported))
  }

  async fn sleep(&self, dur: Duration) {
    let target = self.bus.borrow().now + dur;
    poll_fn(|_| {
      let mut bus = self.bus.borrow_mut();
      if bus.now >= target {
        Poll::Ready(())
      } else {
        bus.wake_li.push(target);
        Poll::Pending
      }
    })
    .await;
  }

  fn now(&self) -> Instant {
    self.bus.borrow().now
  }
}

#[test]
fn both_easy_sym_stride_punch_succeeds() -> Void {
  let bus = Rc::new(RefCell::new(EasySymBus {
    now: Instant::now(),
    inbox_li: Vec::new(),
    wake_li: Vec::new(),
  }));
  let chan = Rc::new(ChanPair {
    a_to_b: RefCell::new(VecDeque::new()),
    b_to_a: RefCell::new(VecDeque::new()),
  });

  let host_a = EasySymHost {
    bus: Rc::clone(&bus),
    ip: [192, 0, 2, 1],
    next_port: RefCell::new(30000),
  };
  let host_b = EasySymHost {
    bus: Rc::clone(&bus),
    ip: [192, 0, 2, 2],
    next_port: RefCell::new(31000),
  };
  let sig_a = PipeSig {
    pair: Rc::clone(&chan),
    is_a: true,
  };
  let sig_b = PipeSig {
    pair: Rc::clone(&chan),
    is_a: false,
  };

  let prof_a = PunchProfile::new(NatType::SymmetricEasyInc, 2, 99, Vec::new());
  let prof_b = PunchProfile::new(NatType::SymmetricEasyInc, 2, 10, Vec::new());

  let strat = SymPuncher::both_easy_sym();
  assert_eq!(strat.method(), PunchMethod::BothEasySym);
  assert_eq!(strat.signal_range(), (0x0300, 0x03FF));

  let ctx_a = PunchContext::new(
    &host_a,
    &sig_a,
    0xCAFE_1234,
    &prof_a,
    &prof_b,
    Duration::from_secs(1),
  );
  let ctx_b = PunchContext::new(
    &host_b,
    &sig_b,
    0xCAFE_1234,
    &prof_b,
    &prof_a,
    Duration::from_secs(1),
  );

  let (res_a, res_b) = drive_pair(&bus, strat.initiate(&ctx_a), strat.respond(&ctx_b));
  assert_eq!(res_a?.len(), 1);
  assert_eq!(res_b?.len(), 1);
  OK
}

#[test]
fn sym_defaults_match_easytier_socket_arrays() -> Void {
  let sym = SymPuncher::sym_to_cone();
  assert_eq!(sym.sym_pool_cnt, mpath_punch::SYM_SOCKET_CNT);
  assert_eq!(sym.sym_pool_cnt, 84);
  assert!(sym.spray_cnt >= 600 && sym.spray_cnt <= 800);
  assert_eq!(sym.easy_pool_cnt, mpath_punch::BOTH_EASY_SYM_SOCKET_CNT);
  assert_eq!(sym.easy_pool_cnt, 25);
  OK
}

#[test]
fn port_spray_is_full_cycle_without_repetition() -> Void {
  let mut spray = PortSpray::new(0x1234_5678);
  let mut seen = vec![false; 65536];
  let ring_len = 65536 - 1024;
  for _ in 0..ring_len {
    let port = spray.next_port();
    assert!(port >= 1024);
    let slot = usize::from(port);
    assert!(
      !seen[slot],
      "port {port} repeated before the ring was exhausted"
    );
    seen[slot] = true;
  }
  OK
}

#[test]
fn both_easy_sym_prediction_wraps_port_ring_for_arbitrary_stride() -> Void {
  let mut ref_addr = LinkAddr::unspec(LinkKind::UdpV4);
  ref_addr.ip[12..16].copy_from_slice(&[203, 0, 113, 10]);
  ref_addr.port_hint = 65530;

  let mut local_addr = LinkAddr::unspec(LinkKind::UdpV4);
  local_addr.ip[12..16].copy_from_slice(&[192, 168, 1, 20]);
  local_addr.port_hint = 50000;

  let local = PunchProfile::new(NatType::SymmetricEasyInc, 2, 11, Vec::new());
  let remote = PunchProfile::new(
    NatType::SymmetricEasyInc,
    3,
    22,
    vec![
      Candidate {
        addr: local_addr,
        priority: 50,
        reflexive: false,
      },
      Candidate {
        addr: ref_addr,
        priority: 120,
        reflexive: true,
      },
    ],
  );
  let (dst_li, per_tick) = build_family_dst_li(&local, &remote, 16, 4);
  assert_eq!(per_tick, 1);
  assert_eq!(dst_li.len(), 1);
  // DST_PORT_OFFSET = 20 => (65530 - 1024 + 20) % 64512 = 14 => 1038.
  assert_eq!(dst_li[0].ip, ref_addr.ip);
  assert_eq!(dst_li[0].port_hint, 1038);
  OK
}
