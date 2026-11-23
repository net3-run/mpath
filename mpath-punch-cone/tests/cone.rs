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
  Candidate, Error, PunchContext, PunchHost, PunchMethod, PunchProfile, PunchSignal, PunchStrategy,
};
use mpath_punch_cone::ConePuncher;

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
  bus: &Rc<RefCell<NetBus>>,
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
    bus.borrow_mut().now += Duration::from_millis(5);
  }
  panic!("concurrent punch futures did not settle within 400 polls")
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

struct NetBus {
  now: Instant,
  next_port: u16,
  inbox_li: InboxList,
}

struct MemUdp {
  bus: Rc<RefCell<NetBus>>,
  slot: usize,
  meta: LinkMeta,
}

impl AsyncLink<Vec<u8>> for MemUdp {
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

struct MemHost {
  bus: Rc<RefCell<NetBus>>,
  ip: [u8; 4],
}

impl PunchHost for MemHost {
  type Buf = Vec<u8>;
  type Link = MemUdp;

  fn alloc_buf(&self) -> Vec<u8> {
    Vec::with_capacity(128)
  }

  async fn bind_udp(&self, local: &LinkAddr) -> mpath_punch::Result<Self::Link> {
    let mut bus = self.bus.borrow_mut();
    let port = if local.port_hint != 0 {
      local.port_hint
    } else {
      let p = bus.next_port;
      bus.next_port += 1;
      p
    };
    let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
    addr.ip[12..16].copy_from_slice(&self.ip);
    addr.port_hint = port;
    let slot = bus.inbox_li.len();
    bus.inbox_li.push((addr, VecDeque::new()));
    Ok(MemUdp {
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
    let deadline = self.now() + dur;
    poll_fn(|_| {
      if self.now() >= deadline {
        Poll::Ready(())
      } else {
        Poll::Pending
      }
    })
    .await;
  }

  fn now(&self) -> Instant {
    self.bus.borrow().now
  }
}

fn v4(ip: [u8; 4], port: u16) -> LinkAddr {
  let mut a = LinkAddr::unspec(LinkKind::UdpV4);
  a.ip[12..16].copy_from_slice(&ip);
  a.port_hint = port;
  a
}

#[test]
fn cone_multiport_punch_succeeds_zero_fd() -> Void {
  let bus = Rc::new(RefCell::new(NetBus {
    now: Instant::now(),
    next_port: 40000,
    inbox_li: Vec::new(),
  }));
  let chan = Rc::new(ChanPair {
    a_to_b: RefCell::new(VecDeque::new()),
    b_to_a: RefCell::new(VecDeque::new()),
  });

  let host_a = MemHost {
    bus: Rc::clone(&bus),
    ip: [10, 0, 0, 1],
  };
  let host_b = MemHost {
    bus: Rc::clone(&bus),
    ip: [10, 0, 0, 2],
  };
  let sig_a = PipeSig {
    pair: Rc::clone(&chan),
    is_a: true,
  };
  let sig_b = PipeSig {
    pair: Rc::clone(&chan),
    is_a: false,
  };

  let prof_a = PunchProfile::new(
    NatType::FullCone,
    0,
    99,
    vec![Candidate {
      addr: v4([10, 0, 0, 1], 41000),
      priority: 10,
      reflexive: false,
    }],
  );
  let prof_b = PunchProfile::new(
    NatType::PortRestricted,
    0,
    10,
    vec![Candidate {
      addr: v4([10, 0, 0, 2], 42000),
      priority: 10,
      reflexive: false,
    }],
  );

  let strat = ConePuncher {
    port_cnt: 2,
    ..ConePuncher::default()
  };
  assert_eq!(strat.method(), PunchMethod::Cone);
  assert_eq!(strat.signal_range(), (0x0200, 0x02FF));

  let ctx_a = PunchContext::new(
    &host_a,
    &sig_a,
    0xDEAD_BEEF,
    &prof_a,
    &prof_b,
    Duration::from_secs(1),
  );
  let ctx_b = PunchContext::new(
    &host_b,
    &sig_b,
    0xDEAD_BEEF,
    &prof_b,
    &prof_a,
    Duration::from_secs(1),
  );

  let (res_a, res_b) = drive_pair(&bus, strat.initiate(&ctx_a), strat.respond(&ctx_b));
  let paths_a = res_a?;
  let paths_b = res_b?;
  assert_eq!(paths_a.len(), 2);
  assert_eq!(paths_b.len(), 2);
  OK
}
