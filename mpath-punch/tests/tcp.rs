use std::{
  cell::RefCell,
  collections::VecDeque,
  future::{Future, poll_fn},
  pin::pin,
  rc::Rc,
  task::{Context, Poll, Waker},
  time::{Duration, Instant},
};

use aok::{OK, Void};
use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::ControlMsg;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult,
};
use mpath_nat::NatType;
use mpath_punch::{
  Candidate, Error, PunchContext, PunchHost, PunchMethod, PunchPacket, PunchProfile, PunchSignal,
  PunchStrategy, TcpPuncher,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn drive_pair<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  let mut a = pin!(a);
  let mut b = pin!(b);
  let mut out_a = None;
  let mut out_b = None;
  for _ in 0..200 {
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
  }
  panic!("tcp punch futures did not settle")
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

struct TcpBus {
  now: Instant,
  a_to_b: VecDeque<Vec<u8>>,
  b_to_a: VecDeque<Vec<u8>>,
}

struct SimTcpLink {
  bus: Rc<RefCell<TcpBus>>,
  is_a: bool,
  meta: LinkMeta,
  peer: LinkAddr,
}

impl AsyncLink<Vec<u8>> for SimTcpLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: Vec<u8>) -> (LinkResult<usize>, Vec<u8>) {
    let mut bus = self.bus.borrow_mut();
    if self.is_a {
      bus.a_to_b.push_back(buf.clone());
    } else {
      bus.b_to_a.push_back(buf.clone());
    }
    (Ok(buf.len()), buf)
  }

  async fn recv_from(&self, mut buf: Vec<u8>) -> (LinkResult<(usize, LinkAddr)>, Vec<u8>) {
    let peer = self.peer;
    let data = poll_fn(|_| {
      let mut bus = self.bus.borrow_mut();
      let q = if self.is_a {
        &mut bus.b_to_a
      } else {
        &mut bus.a_to_b
      };
      if let Some(pkt) = q.pop_front() {
        Poll::Ready(pkt)
      } else {
        Poll::Pending
      }
    })
    .await;
    buf.clear();
    buf.extend_from_slice(&data);
    (Ok((data.len(), peer)), buf)
  }
}

struct TcpSimHost {
  bus: Rc<RefCell<TcpBus>>,
  is_a: bool,
  local: LinkAddr,
}

impl PunchHost for TcpSimHost {
  type Buf = Vec<u8>;
  type Link = SimTcpLink;

  fn alloc_buf(&self) -> Vec<u8> {
    Vec::with_capacity(128)
  }

  async fn bind_udp(&self, _local: &LinkAddr) -> mpath_punch::Result<Self::Link> {
    Err(Error::Link(LinkError::Unsupported))
  }

  async fn bind_udp_pool(
    &self,
    _local: &LinkAddr,
    _cnt: usize,
  ) -> mpath_punch::Result<Vec<Self::Link>> {
    Err(Error::Link(LinkError::Unsupported))
  }

  async fn tcp_sim_open(
    &self,
    _local: &LinkAddr,
    remote: &LinkAddr,
    _timeout: Duration,
  ) -> mpath_punch::Result<Self::Link> {
    Ok(SimTcpLink {
      bus: Rc::clone(&self.bus),
      is_a: self.is_a,
      meta: LinkMeta {
        id: LinkId(0),
        kind: LinkKind::TcpV4,
        caps: LinkCaps::RELIABLE_STREAM,
        mtu: 1460,
        gso_max_seg: 1,
        local: self.local,
      },
      peer: *remote,
    })
  }

  async fn sleep(&self, dur: Duration) {
    let mut yielded = false;
    poll_fn(|_| {
      if !yielded {
        yielded = true;
        self.bus.borrow_mut().now += dur;
        Poll::Pending
      } else {
        Poll::Ready(())
      }
    })
    .await;
  }

  fn now(&self) -> Instant {
    self.bus.borrow().now
  }
}

fn tcp_v4(ip: [u8; 4], port: u16) -> LinkAddr {
  let mut a = LinkAddr::unspec(LinkKind::TcpV4);
  a.ip[12..16].copy_from_slice(&ip);
  a.port_hint = port;
  a
}

#[test]
fn tcp_sim_open_verifies_session_token() -> Void {
  let bus = Rc::new(RefCell::new(TcpBus {
    now: Instant::now(),
    a_to_b: VecDeque::new(),
    b_to_a: VecDeque::new(),
  }));
  let chan = Rc::new(ChanPair {
    a_to_b: RefCell::new(VecDeque::new()),
    b_to_a: RefCell::new(VecDeque::new()),
  });

  let addr_a = tcp_v4([198, 51, 100, 10], 45001);
  let addr_b = tcp_v4([198, 51, 100, 20], 45002);
  let host_a = TcpSimHost {
    bus: Rc::clone(&bus),
    is_a: true,
    local: addr_a,
  };
  let host_b = TcpSimHost {
    bus: Rc::clone(&bus),
    is_a: false,
    local: addr_b,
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
    NatType::PortRestricted,
    0,
    99,
    vec![Candidate {
      addr: addr_a,
      priority: 10,
      reflexive: false,
    }],
  );
  let prof_b = PunchProfile::new(
    NatType::PortRestricted,
    0,
    10,
    vec![Candidate {
      addr: addr_b,
      priority: 10,
      reflexive: false,
    }],
  );

  let strat = TcpPuncher::default();
  assert_eq!(strat.method(), PunchMethod::TcpSimOpen);
  assert_eq!(strat.signal_range(), (0x0400, 0x04FF));

  let ctx_a = PunchContext::new(
    &host_a,
    &sig_a,
    0xABCD_1234,
    &prof_a,
    &prof_b,
    Duration::from_secs(1),
  );
  let ctx_b = PunchContext::new(
    &host_b,
    &sig_b,
    0xABCD_1234,
    &prof_b,
    &prof_a,
    Duration::from_secs(1),
  );

  let (res_a, res_b) = drive_pair(strat.initiate(&ctx_a), strat.respond(&ctx_b));
  let path_a_li = res_a?;
  let path_b_li = res_b?;
  assert_eq!(path_a_li.len(), 1);
  assert_eq!(path_b_li.len(), 1);
  assert!(
    path_a_li[0]
      .link
      .meta()
      .caps
      .contains(LinkCaps::RELIABLE_STREAM)
  );
  OK
}

#[test]
fn tcp_pong_drain_exits_on_pong_without_eating_session_frame() -> Void {
  let bus = Rc::new(RefCell::new(TcpBus {
    now: Instant::now(),
    a_to_b: VecDeque::new(),
    b_to_a: VecDeque::new(),
  }));
  let chan = Rc::new(ChanPair {
    a_to_b: RefCell::new(VecDeque::new()),
    b_to_a: RefCell::new(VecDeque::new()),
  });

  let addr_a = tcp_v4([198, 51, 100, 10], 45011);
  let addr_b = tcp_v4([198, 51, 100, 20], 45012);
  let host_a = TcpSimHost {
    bus: Rc::clone(&bus),
    is_a: true,
    local: addr_a,
  };
  let sig_a = PipeSig {
    pair: Rc::clone(&chan),
    is_a: true,
  };
  let sig_b = PipeSig {
    pair: Rc::clone(&chan),
    is_a: false,
  };

  let mut v6_cand = LinkAddr::unspec(LinkKind::UdpV6);
  v6_cand.ip[0..2].copy_from_slice(&[0x20, 0x01]);
  v6_cand.port_hint = 50000;

  let prof_a = PunchProfile::new(
    NatType::PortRestricted,
    0,
    99,
    vec![
      Candidate {
        addr: v6_cand,
        priority: 5,
        reflexive: true,
      },
      Candidate {
        addr: addr_a,
        priority: 10,
        reflexive: false,
      },
    ],
  );
  let prof_b = PunchProfile::new(
    NatType::PortRestricted,
    0,
    10,
    vec![Candidate {
      addr: addr_b,
      priority: 10,
      reflexive: false,
    }],
  );

  // Pre-queue peer Ping, peer Pong, and a subsequent session frame in order.
  let token = 0x1122_3344;
  let peer_ping = PunchPacket::ping(token, 10, 1);
  let mut ping_raw = vec![0u8; mpath_punch::PUNCH_PKT_LEN];
  peer_ping.encode_to(&mut ping_raw)?;
  let peer_pong = PunchPacket::ping(token, 99, 1).pong(10);
  let mut pong_raw = vec![0u8; mpath_punch::PUNCH_PKT_LEN];
  peer_pong.encode_to(&mut pong_raw)?;
  let session_hello = b"SESSION_HELLO".to_vec();
  {
    let mut b = bus.borrow_mut();
    b.b_to_a.push_back(ping_raw);
    b.b_to_a.push_back(pong_raw);
    b.b_to_a.push_back(session_hello.clone());
  }

  let strat = TcpPuncher::default();
  let ctx_a = PunchContext::new(
    &host_a,
    &sig_a,
    token,
    &prof_a,
    &prof_b,
    Duration::from_secs(1),
  );
  let ctx_b = PunchContext::new(
    &host_a,
    &sig_b,
    token,
    &prof_b,
    &prof_a,
    Duration::from_secs(1),
  );

  struct WireAddrList(Vec<LinkAddr>);
  impl Encode for WireAddrList {
    fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
      encode_slice(w, &self.0, 8)
    }
  }
  impl<'de> Decode<'de> for WireAddrList {
    fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
      Ok(Self(decode_vec_bounded(r, 8)?))
    }
  }

  let (res_a, res_ctl) = drive_pair(strat.initiate(&ctx_a), async {
    let (req_id, adv_li): (u32, WireAddrList) =
      mpath_punch::recv_ctl_decode(&ctx_b, mpath_punch::MSG_TCP_SYN).await?;
    // Ensure mixed IPv6 reflexive candidate did not leak as a corrupted IPv4 entry.
    assert!(adv_li.0.iter().all(|a| a.kind == LinkKind::TcpV4));
    mpath_punch::send_ctl_encode(
      &ctx_b,
      mpath_punch::MSG_TCP_GO,
      req_id,
      &WireAddrList(vec![addr_b]),
    )
    .await
  });
  res_ctl?;
  let path_li = res_a?;
  assert_eq!(path_li.len(), 1);
  // Session frame queued right after peer Pong must remain unread for mpath-core.
  let (rx_res, rx_buf) = drive_pair(path_li[0].link.recv_from(Vec::new()), async {}).0;
  let (rx_len, _) = rx_res?;
  assert_eq!(&rx_buf[..rx_len], session_hello.as_slice());
  OK
}
