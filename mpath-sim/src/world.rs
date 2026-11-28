use std::{
  cell::RefCell,
  cmp::{Ordering, Reverse},
  collections::{BinaryHeap, VecDeque},
  future::{Future, poll_fn},
  io::{Error as IoError, ErrorKind},
  mem,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
  time::{Duration, Instant},
};

use bytes::Bytes;
use fastrand::Rng;
use ihash::{HashMap, HashMapExt};
use mpath_core::{
  MpSession, Role,
  wire::{Header, PacketKind},
};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint, Result as CtlResult};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, OwnedBuf,
  Result as LinkResult, RxMeta,
};
use mpath_nat::NatType;
use mpath_punch::{Error as PunchError, PunchHost, PunchSignal, Result as PunchResult};

use crate::{
  clock::SimClock,
  error::{Error, Result},
  nat::SimNat,
  pcap::PcapWriter,
  profile::{ChannelShaper, LinkProfile, SimLinkStat},
};

const MTU_UDP: u16 = 1472;
const MTU_TCP: u16 = 1460;
const STUN_ADDR_V4: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 3478);

/// Owned byte buffer for simulated links.
#[derive(Clone, Debug, Default)]
pub struct SimPage(pub Vec<u8>);

impl SimPage {
  #[must_use]
  pub fn new(cap: usize) -> Self {
    Self(Vec::with_capacity(cap))
  }
}

impl OwnedBuf for SimPage {
  fn as_slice(&self) -> &[u8] {
    &self.0
  }

  fn as_mut_slice(&mut self) -> &mut [u8] {
    &mut self.0
  }

  fn clear(&mut self) {
    self.0.clear();
  }

  fn copy_from(&mut self, src: &[u8]) {
    self.0.clear();
    self.0.extend_from_slice(src);
  }

  fn truncate(&mut self, len: usize) {
    self.0.truncate(len);
  }

  fn capacity(&self) -> usize {
    self.0.capacity()
  }

  fn ensure_cap(&mut self, cap: usize) -> bool {
    OwnedBuf::ensure_cap(&mut self.0, cap)
  }

  fn prepend(&mut self, prefix: &[u8]) -> bool {
    OwnedBuf::prepend(&mut self.0, prefix)
  }
}

#[derive(Clone, Eq, PartialEq)]
struct InflightPkt {
  deliver_us: u64,
  seq_id: u64,
  dst_node: usize,
  is_tcp: bool,
  dst_ext_port: u16,
  src_ext_sa: SocketAddr,
  src_ext_link: LinkAddr,
  payload: Bytes,
  ecn: u8,
}

impl Ord for InflightPkt {
  fn cmp(&self, other: &Self) -> Ordering {
    self
      .deliver_us
      .cmp(&other.deliver_us)
      .then_with(|| self.seq_id.cmp(&other.seq_id))
  }
}

impl PartialOrd for InflightPkt {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

/// One transmitted datagram's decoded header identity, recorded while tracing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimPacketTrace {
  pub node_id: usize,
  pub kind: PacketKind,
  pub pkt_seq: u32,
  pub len: usize,
}

struct SimSocket {
  node_id: usize,
  local_port: u16,
  is_tcp: bool,
  closed: bool,
  inbox: VecDeque<(LinkAddr, Bytes, u8)>,
  rx_waker: Option<Waker>,
  shaper: Option<ChannelShaper>,
}

struct SimNode {
  pub_ip: Ipv4Addr,
  priv_ip: Ipv4Addr,
  nat: SimNat,
  profile: LinkProfile,
  per_flow_policer: bool,
  shared_shaper: ChannelShaper,
  flow_shaper: HashMap<(u16, SocketAddr), ChannelShaper>,
  next_port: u16,
}

struct PendingTcpSyn {
  node_id: usize,
  ext_src: SocketAddr,
  dst_ext: SocketAddr,
  sock_id: usize,
  peer_link: Option<LinkAddr>,
  waker: Option<Waker>,
}

/// Deterministic discrete-event network simulator owning clock, PRNG, NATs, shapers, and sockets.
pub struct SimWorldInner {
  pub clock: SimClock,
  pub rng: Rng,
  node_li: Vec<SimNode>,
  sock_li: Vec<SimSocket>,
  sock_by_addr: HashMap<(usize, bool, u16), usize>,
  node_by_ip: HashMap<Ipv4Addr, usize>,
  inflight: BinaryHeap<Reverse<InflightPkt>>,
  pending_tcp_syn: Vec<PendingTcpSyn>,
  pcap: Option<PcapWriter<Vec<u8>>>,
  trace: Option<Vec<SimPacketTrace>>,
  seq_id: u64,
  next_link_id: u32,
}

/// Shared handle to a deterministic virtual network world.
#[derive(Clone)]
pub struct SimWorld {
  inner: Rc<RefCell<SimWorldInner>>,
}

impl SimWorld {
  #[must_use]
  pub fn new(seed: u64) -> Self {
    Self {
      inner: Rc::new(RefCell::new(SimWorldInner {
        clock: SimClock::new(Instant::now()),
        rng: Rng::with_seed(seed),
        node_li: Vec::new(),
        sock_li: Vec::new(),
        sock_by_addr: HashMap::new(),
        node_by_ip: HashMap::new(),
        inflight: BinaryHeap::new(),
        pending_tcp_syn: Vec::new(),
        pcap: None,
        trace: None,
        seq_id: 0,
        next_link_id: 1,
      })),
    }
  }

  /// Enables in-memory libpcap capture across all delivered simulated packets.
  pub fn enable_pcap(&self) {
    let inner = &mut *self.inner.borrow_mut();
    if let Ok(writer) = PcapWriter::new(Vec::new()) {
      inner.pcap = Some(writer);
    }
  }

  /// Consumes and returns captured libpcap bytes if capture was enabled.
  #[must_use]
  pub fn take_pcap(&self) -> Option<Vec<u8>> {
    self
      .inner
      .borrow_mut()
      .pcap
      .take()
      .map(PcapWriter::into_inner)
  }

  /// Enables per-datagram header tracing for FEC/overhead assertions.
  pub fn enable_trace(&self) {
    self.inner.borrow_mut().trace = Some(Vec::new());
  }

  /// Consumes the recorded datagram traces if tracing was enabled.
  #[must_use]
  pub fn take_trace(&self) -> Vec<SimPacketTrace> {
    self.inner.borrow_mut().trace.take().unwrap_or_default()
  }

  /// Registers a simulated node behind `nat` with `pub_ip` and shared link `profile`.
  pub fn add_node(&self, nat: NatType, pub_ip: Ipv4Addr, profile: LinkProfile) -> usize {
    self.add_node_with_nat(SimNat::new(nat, pub_ip), profile, false)
  }

  /// Registers a node with custom [`SimNat`] and optional per-5-tuple policer isolation.
  pub fn add_node_with_nat(
    &self,
    nat: SimNat,
    profile: LinkProfile,
    per_flow_policer: bool,
  ) -> usize {
    let mut inner = self.inner.borrow_mut();
    let id = inner.node_li.len();
    let priv_ip = Ipv4Addr::new(
      10,
      0,
      u8::try_from((id >> 8) & 0xFF).unwrap_or(0),
      u8::try_from(id & 0xFF).unwrap_or(0),
    );
    let pub_ip = nat.pub_ip;
    inner.node_by_ip.insert(pub_ip, id);
    inner.node_li.push(SimNode {
      pub_ip,
      priv_ip,
      nat,
      profile,
      per_flow_policer,
      shared_shaper: ChannelShaper::new(profile),
      flow_shaper: HashMap::new(),
      next_port: 30000,
    });
    id
  }

  /// Binds a simulated UDP or TCP socket on `node_id` (port `0` assigns sequentially).
  pub fn bind_socket(&self, node_id: usize, is_tcp: bool, req_port: u16) -> Result<SimLink> {
    self.bind_socket_with_mtu(
      node_id,
      is_tcp,
      req_port,
      if is_tcp { MTU_TCP } else { MTU_UDP },
    )
  }

  /// Binds a socket advertising a custom path MTU (e.g. a 1280-byte overlay).
  pub fn bind_socket_with_mtu(
    &self,
    node_id: usize,
    is_tcp: bool,
    req_port: u16,
    mtu: u16,
  ) -> Result<SimLink> {
    let mut inner = self.inner.borrow_mut();
    if node_id >= inner.node_li.len() {
      return Err(Error::BadNode(node_id));
    }
    let port = if req_port != 0 {
      // Explicit binds simulate `SO_REUSEADDR`/`SO_REUSEPORT` needed by simultaneous hole punching.
      req_port
    } else {
      loop {
        let cand = {
          let node = &mut inner.node_li[node_id];
          let c = node.next_port;
          node.next_port = if node.next_port >= 60000 {
            30000
          } else {
            node.next_port + 1
          };
          c
        };
        if !inner.sock_by_addr.contains_key(&(node_id, is_tcp, cand)) {
          break cand;
        }
      }
    };
    let pub_ip = inner.node_li[node_id].pub_ip;
    let priv_ip = inner.node_li[node_id].priv_ip;
    let sock_id = inner.sock_li.len();
    inner.sock_li.push(SimSocket {
      node_id,
      local_port: port,
      is_tcp,
      closed: false,
      inbox: VecDeque::new(),
      rx_waker: None,
      shaper: None,
    });
    inner.sock_by_addr.insert((node_id, is_tcp, port), sock_id);

    let link_id = LinkId(inner.next_link_id);
    inner.next_link_id = inner.next_link_id.wrapping_add(1);
    let kind = if is_tcp {
      LinkKind::TcpV4
    } else {
      LinkKind::UdpV4
    };
    let local_ip = if inner.node_li[node_id].nat.nat.is_open() {
      pub_ip
    } else {
      priv_ip
    };
    let local = v4_link_addr(kind, local_ip, port);
    let caps = if is_tcp {
      LinkCaps::RELIABLE_STREAM
    } else {
      LinkCaps::NONE
    };
    Ok(SimLink {
      world: self.clone(),
      sock_id,
      meta: LinkMeta {
        id: link_id,
        kind,
        caps,
        mtu,
        gso_max_seg: 1,
        local,
      },
      fixed_remote: None,
    })
  }

  /// Queries/creates the external STUN-reflected address of a bound UDP socket.
  #[must_use]
  pub fn stun_reflect(&self, link: &SimLink) -> LinkAddr {
    let mut guard = self.inner.borrow_mut();
    let inner = &mut *guard;
    let sock = &inner.sock_li[link.sock_id];
    let node_id = sock.node_id;
    let local_port = sock.local_port;
    let is_tcp = sock.is_tcp;
    let ext =
      inner.node_li[node_id]
        .nat
        .on_outbound(local_port, is_tcp, STUN_ADDR_V4, &mut inner.rng);
    v4_link_addr(
      link.meta.kind,
      match ext.ip() {
        IpAddr::V4(ip) => ip,
        IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
      },
      ext.port(),
    )
  }

  /// Sends one payload directly from `link` toward `dst` without awaiting.
  pub fn send_via(&self, link: &SimLink, dst: &LinkAddr, payload: &[u8]) -> LinkResult<usize> {
    self.send_packet(link.sock_id, dst, payload)
  }

  /// Returns external socket address for an open/cone node socket.
  #[must_use]
  pub fn node_pub_addr(&self, node_id: usize, kind: LinkKind, port: u16) -> LinkAddr {
    let ip = self.inner.borrow().node_li[node_id].pub_ip;
    v4_link_addr(kind, ip, port)
  }

  /// Replaces the shared traffic profile on `node_id` and its flow shapers.
  pub fn set_node_profile(&self, node_id: usize, profile: LinkProfile) {
    let mut inner = self.inner.borrow_mut();
    if let Some(node) = inner.node_li.get_mut(node_id) {
      node.profile = profile;
      node.shared_shaper.profile = profile;
      for s in node.flow_shaper.values_mut() {
        s.profile = profile;
      }
    }
  }

  /// Assigns or updates an independent per-socket profile override.
  pub fn set_socket_profile(&self, link: &SimLink, profile: LinkProfile) {
    let mut inner = self.inner.borrow_mut();
    if let Some(sock) = inner.sock_li.get_mut(link.sock_id) {
      match sock.shaper.as_mut() {
        Some(shaper) => shaper.profile = profile,
        None => sock.shaper = Some(ChannelShaper::new(profile)),
      }
    }
  }

  /// Toggles total packet drop blackout on `node_id` cleanly.
  pub fn set_blackout(&self, node_id: usize, blackout: bool) {
    let mut inner = self.inner.borrow_mut();
    if let Some(node) = inner.node_li.get_mut(node_id) {
      node.profile.blackout = blackout;
      node.shared_shaper.profile.blackout = blackout;
      for s in node.flow_shaper.values_mut() {
        s.profile.blackout = blackout;
      }
    }
  }

  /// Toggles packet blackout strictly on one bound socket `link`.
  pub fn set_socket_blackout(&self, link: &SimLink, blackout: bool) {
    let mut inner = self.inner.borrow_mut();
    let Some(node_id) = inner.sock_li.get(link.sock_id).map(|s| s.node_id) else {
      return;
    };
    let base_profile = inner.node_li[node_id].profile;
    let sock = &mut inner.sock_li[link.sock_id];
    let shaper = sock
      .shaper
      .get_or_insert_with(|| ChannelShaper::new(base_profile));
    shaper.profile.blackout = blackout;
  }

  /// Simulates NAT rebinding / public IP roaming on `node_id`, flushing old NAT state.
  pub fn rebind_nat(&self, node_id: usize, new_pub_ip: Ipv4Addr) {
    let mut inner = self.inner.borrow_mut();
    let old_ip = inner.node_li[node_id].pub_ip;
    if inner.node_by_ip.get(&old_ip) == Some(&node_id) {
      inner.node_by_ip.remove(&old_ip);
    }
    inner.node_by_ip.insert(new_pub_ip, node_id);
    let node = &mut inner.node_li[node_id];
    node.pub_ip = new_pub_ip;
    node.nat.rebind(new_pub_ip);
  }

  /// Aggregated link statistics for `node_id`.
  #[must_use]
  pub fn node_stat(&self, node_id: usize) -> SimLinkStat {
    fn add_stat(dst: &mut SimLinkStat, src: &SimLinkStat) {
      dst.tx_pkt += src.tx_pkt;
      dst.rx_pkt += src.rx_pkt;
      dst.tx_byte += src.tx_byte;
      dst.rx_byte += src.rx_byte;
      dst.drop_random += src.drop_random;
      dst.drop_queue += src.drop_queue;
      dst.drop_policer += src.drop_policer;
      dst.drop_nat += src.drop_nat;
      dst.drop_blocked += src.drop_blocked;
      dst.drop_blackout += src.drop_blackout;
      dst.drop_mtu += src.drop_mtu;
      dst.drop_codel += src.drop_codel;
      dst.mark_ecn += src.mark_ecn;
      dst.tcp_rto += src.tcp_rto;
      dst.reorder_pkt += src.reorder_pkt;
    }

    let inner = self.inner.borrow();
    let node = &inner.node_li[node_id];
    let mut total = node.shared_shaper.stat;
    for s in node.flow_shaper.values() {
      add_stat(&mut total, &s.stat);
    }
    for sock in &inner.sock_li {
      if sock.node_id == node_id
        && let Some(shaper) = &sock.shaper
      {
        add_stat(&mut total, &shaper.stat);
      }
    }
    total
  }

  #[must_use]
  pub fn now(&self) -> Instant {
    self.inner.borrow().clock.now()
  }

  #[must_use]
  pub fn elapsed(&self) -> Duration {
    self.inner.borrow().clock.elapsed()
  }

  /// Advances virtual time without requiring a scheduled event (test helper).
  pub fn advance_by(&self, dur: Duration) {
    self.inner.borrow_mut().clock.advance_by(dur);
  }

  pub fn send_packet(&self, sock_id: usize, dst: &LinkAddr, payload: &[u8]) -> LinkResult<usize> {
    self.send_packet_bytes(sock_id, dst, Bytes::copy_from_slice(payload))
  }

  /// Sends an owned payload without copying it into the in-flight heap.
  pub fn send_packet_bytes(
    &self,
    sock_id: usize,
    dst: &LinkAddr,
    payload: Bytes,
  ) -> LinkResult<usize> {
    let byte_len = payload.len();
    let dst_sa = dst.to_socket_addr().map_err(|_| LinkError::Addr)?;
    let dst_ip = match dst_sa.ip() {
      IpAddr::V4(ip) => ip,
      IpAddr::V6(_) => return Err(LinkError::Addr),
    };

    let mut guard = self.inner.borrow_mut();
    let inner = &mut *guard;
    let now_us = inner.clock.now_us();
    let sock = &inner.sock_li[sock_id];
    if sock.closed {
      return Err(LinkError::Closed);
    }
    let src_node = sock.node_id;
    let src_port = sock.local_port;
    let is_tcp = sock.is_tcp;

    let ext_src = inner.node_li[src_node]
      .nat
      .on_outbound(src_port, is_tcp, dst_sa, &mut inner.rng);

    // Trace every datagram the sender actually offers to the wire, including
    // ones the shaper later drops: FEC overhead is a sender-side property.
    if let Some(trace) = inner.trace.as_mut() {
      let mut r = mpath_codec::Reader::new(&payload);
      if let Ok(hdr) = Header::decode(&mut r) {
        trace.push(SimPacketTrace {
          node_id: src_node,
          kind: hdr.kind,
          pkt_seq: hdr.pkt_seq,
          len: payload.len(),
        });
      }
    }

    let delivery = if inner.sock_li[sock_id].shaper.is_some() {
      inner.sock_li[sock_id]
        .shaper
        .as_mut()
        .expect("checked")
        .schedule_packet(now_us, byte_len, !is_tcp, &mut inner.rng)
    } else {
      let node = &mut inner.node_li[src_node];
      if node.per_flow_policer {
        let base_profile = node.profile;
        let mut ecn = if is_tcp {
          mpath_link::ECN_NOT_ECT
        } else {
          mpath_link::ECN_ECT0
        };
        let policer_ok = node
          .flow_shaper
          .entry((src_port, dst_sa))
          .or_insert_with(|| ChannelShaper::new(base_profile))
          .meter_policer(now_us, byte_len, !is_tcp, &mut ecn);
        if policer_ok {
          node
            .shared_shaper
            .schedule_transit(now_us, byte_len, !is_tcp, false, ecn, &mut inner.rng)
        } else {
          node.shared_shaper.stat.tx_pkt += 1;
          node.shared_shaper.stat.tx_byte = node
            .shared_shaper
            .stat
            .tx_byte
            .saturating_add(byte_len as u64);
          None
        }
      } else {
        node
          .shared_shaper
          .schedule_packet(now_us, byte_len, !is_tcp, &mut inner.rng)
      }
    };

    let Some((deliver_us, ecn)) = delivery else {
      return Ok(byte_len);
    };

    let Some(&dst_node) = inner.node_by_ip.get(&dst_ip) else {
      return Ok(payload.len());
    };

    if let Some(pcap) = inner.pcap.as_mut() {
      let _ = pcap.write_udp(Duration::from_micros(now_us), ext_src, dst_sa, &payload);
    }

    let seq_id = inner.seq_id;
    inner.seq_id = inner.seq_id.wrapping_add(1);
    let kind = if is_tcp {
      LinkKind::TcpV4
    } else {
      LinkKind::UdpV4
    };
    let ext_src_link = v4_link_addr(
      kind,
      match ext_src.ip() {
        IpAddr::V4(ip) => ip,
        IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
      },
      ext_src.port(),
    );

    inner.inflight.push(Reverse(InflightPkt {
      deliver_us,
      seq_id,
      dst_node,
      is_tcp,
      dst_ext_port: dst_sa.port(),
      src_ext_sa: ext_src,
      src_ext_link: ext_src_link,
      payload,
      ecn,
    }));
    Ok(byte_len)
  }

  /// Polls and delivers one ready datagram into `link`'s socket inbox without awaiting.
  #[must_use]
  pub fn try_recv(&self, link: &SimLink) -> Option<(LinkAddr, Bytes)> {
    self.try_recv_meta(link).map(|(src, data, _)| (src, data))
  }

  /// Polls one ready datagram together with its received ECN codepoint.
  #[must_use]
  pub fn try_recv_meta(&self, link: &SimLink) -> Option<(LinkAddr, Bytes, u8)> {
    let mut inner = self.inner.borrow_mut();
    let item = inner.sock_li[link.sock_id].inbox.pop_front()?;
    let node_id = inner.sock_li[link.sock_id].node_id;
    let stat = &mut inner.node_li[node_id].shared_shaper.stat;
    stat.rx_pkt += 1;
    stat.rx_byte = stat.rx_byte.saturating_add(item.1.len() as u64);
    Some(item)
  }

  /// Advances virtual time cleanly to deliver ready in-flight packets and fire due timers.
  /// Returns `true` when any event was processed.
  pub fn step(&self, max_advance_us: u64) -> bool {
    let (next_pkt_us, next_timer_us) = {
      let inner = self.inner.borrow();
      (
        inner.inflight.peek().map(|r| r.0.deliver_us),
        inner.clock.next_wake_us(),
      )
    };
    let cur = self.inner.borrow().clock.now_us();
    let next_us = match (next_pkt_us, next_timer_us) {
      (Some(a), Some(b)) => Some(a.min(b)),
      (Some(a), None) => Some(a),
      (None, Some(b)) => Some(b),
      (None, None) => None,
    };
    let Some(target) = next_us else {
      return false;
    };
    let capped = target.min(cur.saturating_add(max_advance_us));
    let mut waker_li = Vec::new();
    {
      let mut inner = self.inner.borrow_mut();
      inner.clock.advance_to(capped);
      let now_us = inner.clock.now_us();
      while inner
        .inflight
        .peek()
        .is_some_and(|top| top.0.deliver_us <= now_us)
      {
        if let Some(Reverse(pkt)) = inner.inflight.pop() {
          let dst_local_port = inner.node_li[pkt.dst_node].nat.on_inbound(
            pkt.is_tcp,
            pkt.src_ext_sa,
            pkt.dst_ext_port,
          );
          let Some(dst_local_port) = dst_local_port else {
            inner.node_li[pkt.dst_node].shared_shaper.stat.drop_nat += 1;
            continue;
          };
          let Some(&dst_sock) = inner
            .sock_by_addr
            .get(&(pkt.dst_node, pkt.is_tcp, dst_local_port))
          else {
            continue;
          };
          let sock = &mut inner.sock_li[dst_sock];
          if !sock.closed {
            sock
              .inbox
              .push_back((pkt.src_ext_link, pkt.payload, pkt.ecn));
            if let Some(w) = sock.rx_waker.take() {
              waker_li.push(w);
            }
          }
        }
      }
    }
    for w in waker_li {
      w.wake();
    }
    true
  }

  /// Builds a punch host view pinned to `node_id`.
  #[must_use]
  pub fn host(&self, node_id: usize) -> SimPunchHost {
    SimPunchHost {
      world: self.clone(),
      node_id,
    }
  }
}

/// Simulated UDP/TCP socket implementing [`AsyncLink<SimPage>`].
#[derive(Clone)]
pub struct SimLink {
  world: SimWorld,
  sock_id: usize,
  meta: LinkMeta,
  fixed_remote: Option<LinkAddr>,
}

impl AsyncLink<SimPage> for SimLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, mut buf: SimPage) -> (LinkResult<usize>, SimPage) {
    let target = self.fixed_remote.as_ref().unwrap_or(dst);
    let payload = Bytes::from(mem::take(&mut buf.0));
    let res = self.world.send_packet_bytes(self.sock_id, target, payload);
    (res, buf)
  }

  async fn recv_from(&self, buf: SimPage) -> (LinkResult<(usize, LinkAddr)>, SimPage) {
    let (res, buf) = self.recv_meta_from(buf).await;
    (res.map(|meta| (meta.len, meta.src)), buf)
  }

  async fn recv_meta_from(&self, mut buf: SimPage) -> (LinkResult<RxMeta>, SimPage) {
    let got = poll_fn(|cx| {
      let mut inner = self.world.inner.borrow_mut();
      let (popped, closed, node_id) = {
        let sock = &mut inner.sock_li[self.sock_id];
        if let Some(item) = sock.inbox.pop_front() {
          (Some(item), false, sock.node_id)
        } else if sock.closed {
          (None, true, sock.node_id)
        } else {
          let replace = sock
            .rx_waker
            .as_ref()
            .is_none_or(|w| !w.will_wake(cx.waker()));
          if replace {
            sock.rx_waker = Some(cx.waker().clone());
          }
          (None, false, sock.node_id)
        }
      };
      if let Some((src, data, ecn)) = popped {
        let stat = &mut inner.node_li[node_id].shared_shaper.stat;
        stat.rx_pkt += 1;
        stat.rx_byte = stat.rx_byte.saturating_add(data.len() as u64);
        return Poll::Ready(Ok((src, data, ecn)));
      }
      if closed {
        return Poll::Ready(Err(LinkError::Closed));
      }
      Poll::Pending
    })
    .await;

    match got {
      Ok((src, data, ecn)) => {
        let len = data.len();
        buf.copy_from(&data);
        (
          Ok(RxMeta {
            len,
            src,
            gso_seg: 0,
            ecn,
          }),
          buf,
        )
      }
      Err(err) => (Err(err), buf),
    }
  }
}

/// Simulated peer control channel implementing both [`ControlChannel`] and [`PunchSignal`].
#[derive(Clone)]
pub struct SimControlPair {
  world: SimWorld,
  remote: PeerEndpoint,
  tx_q: Rc<RefCell<VecDeque<(u64, ControlMsg)>>>,
  rx_q: Rc<RefCell<VecDeque<(u64, ControlMsg)>>>,
  rx_waker: Rc<RefCell<Option<Waker>>>,
  peer_waker: Rc<RefCell<Option<Waker>>>,
  latency_us: u64,
}

impl SimControlPair {
  /// Creates a paired control signaling channel with symmetric propagation delay.
  #[must_use]
  pub fn new(
    world: &SimWorld,
    ep_a: PeerEndpoint,
    ep_b: PeerEndpoint,
    one_way: Duration,
  ) -> (Self, Self) {
    let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
    let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
    let w_a = Rc::new(RefCell::new(None));
    let w_b = Rc::new(RefCell::new(None));
    let latency_us = u64::try_from(one_way.as_micros()).unwrap_or(0);
    (
      Self {
        world: world.clone(),
        remote: ep_b,
        tx_q: Rc::clone(&a_to_b),
        rx_q: Rc::clone(&b_to_a),
        rx_waker: Rc::clone(&w_a),
        peer_waker: Rc::clone(&w_b),
        latency_us,
      },
      Self {
        world: world.clone(),
        remote: ep_a,
        tx_q: b_to_a,
        rx_q: a_to_b,
        rx_waker: w_b,
        peer_waker: w_a,
        latency_us,
      },
    )
  }
}

impl ControlChannel for SimControlPair {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> CtlResult<()> {
    let deliver_us = self.world.inner.borrow().clock.now_us() + self.latency_us;
    self.tx_q.borrow_mut().push_back((deliver_us, msg.clone()));
    if let Some(waker) = self.peer_waker.borrow_mut().take() {
      self
        .world
        .inner
        .borrow_mut()
        .clock
        .schedule_wake(deliver_us, &waker);
    }
    Ok(())
  }

  async fn recv(&self) -> CtlResult<ControlMsg> {
    poll_fn(|cx| {
      let now_us = self.world.inner.borrow().clock.now_us();
      let ready_at = {
        let mut rx_q = self.rx_q.borrow_mut();
        match rx_q.front() {
          Some(&(ready_us, _)) if ready_us <= now_us => {
            if let Some((_, msg)) = rx_q.pop_front() {
              return Poll::Ready(Ok(msg));
            }
            None
          }
          Some(&(ready_us, _)) => Some(ready_us),
          None => None,
        }
      };
      if let Some(ready_us) = ready_at {
        self
          .world
          .inner
          .borrow_mut()
          .clock
          .schedule_wake(ready_us, cx.waker());
      }
      *self.rx_waker.borrow_mut() = Some(cx.waker().clone());
      Poll::Pending
    })
    .await
  }

  async fn close(&self) -> CtlResult<()> {
    Ok(())
  }
}

impl PunchSignal for SimControlPair {
  async fn send_msg(&self, msg: &ControlMsg) -> PunchResult<()> {
    Ok(self.send(msg).await?)
  }

  async fn recv_msg(&self) -> PunchResult<ControlMsg> {
    Ok(self.recv().await?)
  }
}

/// [`PunchHost`] bound to a single simulated node inside [`SimWorld`].
pub struct SimPunchHost {
  world: SimWorld,
  node_id: usize,
}

impl SimPunchHost {
  #[must_use]
  pub const fn node_id(&self) -> usize {
    self.node_id
  }

  #[must_use]
  pub fn world(&self) -> &SimWorld {
    &self.world
  }
}

impl PunchHost for SimPunchHost {
  type Buf = SimPage;
  type Link = SimLink;

  fn alloc_buf(&self) -> SimPage {
    SimPage::new(2048)
  }

  async fn bind_udp(&self, local: &LinkAddr) -> PunchResult<Self::Link> {
    self
      .world
      .bind_socket(self.node_id, false, local.port_hint)
      .map_err(|err| PunchError::Link(LinkError::Io(IoError::other(err))))
  }

  async fn bind_udp_pool(&self, local: &LinkAddr, cnt: usize) -> PunchResult<Vec<Self::Link>> {
    let mut li = Vec::with_capacity(cnt);
    for i in 0..cnt {
      let port = if local.port_hint != 0 {
        let delta = u16::try_from(i).map_err(|_| {
          PunchError::Link(LinkError::Io(IoError::new(
            ErrorKind::InvalidInput,
            "simulated UDP port pool index overflow",
          )))
        })?;
        local.port_hint.checked_add(delta).ok_or_else(|| {
          PunchError::Link(LinkError::Io(IoError::new(
            ErrorKind::InvalidInput,
            "simulated UDP port pool exceeds u16::MAX",
          )))
        })?
      } else {
        0
      };
      li.push(
        self
          .world
          .bind_socket(self.node_id, false, port)
          .map_err(|err| PunchError::Link(LinkError::Io(IoError::other(err))))?,
      );
    }
    Ok(li)
  }

  async fn tcp_sim_open(
    &self,
    local: &LinkAddr,
    remote: &LinkAddr,
    timeout: Duration,
  ) -> PunchResult<Self::Link> {
    let remote_sa = remote.to_socket_addr()?;
    let link = self
      .world
      .bind_socket(self.node_id, true, local.port_hint)
      .map_err(|err| PunchError::Link(LinkError::Io(IoError::other(err))))?;
    let sock_id = link.sock_id;
    let local_port = self.world.inner.borrow().sock_li[sock_id].local_port;

    let deadline_us = self
      .world
      .inner
      .borrow()
      .clock
      .now_us()
      .saturating_add(u64::try_from(timeout.as_micros()).unwrap_or(u64::MAX));

    // Register SYN egress through local NAT, then wait for matching peer SYN.
    {
      let mut guard = self.world.inner.borrow_mut();
      let inner = &mut *guard;
      let ext_src =
        inner.node_li[self.node_id]
          .nat
          .on_outbound(local_port, true, remote_sa, &mut inner.rng);

      let dst_ip = match remote_sa.ip() {
        IpAddr::V4(ip) => ip,
        IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
      };
      let match_idx = inner.pending_tcp_syn.iter().position(|p| {
        let p_pub_ip = inner.node_li[p.node_id].pub_ip;
        p.node_id != self.node_id
          && p_pub_ip == dst_ip
          && p.ext_src.port() == remote_sa.port()
          && match p.dst_ext.ip() {
            IpAddr::V4(ip) => ip == inner.node_li[self.node_id].pub_ip,
            IpAddr::V6(_) => false,
          }
          && p.dst_ext.port() == ext_src.port()
      });

      if let Some(idx) = match_idx {
        let mut peer = inner.pending_tcp_syn.swap_remove(idx);
        let peer_ext = v4_link_addr(
          LinkKind::TcpV4,
          match peer.ext_src.ip() {
            IpAddr::V4(ip) => ip,
            IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
          },
          peer.ext_src.port(),
        );
        let me_ext = v4_link_addr(
          LinkKind::TcpV4,
          match ext_src.ip() {
            IpAddr::V4(ip) => ip,
            IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
          },
          ext_src.port(),
        );
        peer.peer_link = Some(me_ext);
        let w = peer.waker.take();
        inner.pending_tcp_syn.push(peer);
        if let Some(waker) = w {
          waker.wake();
        }
        return Ok(SimLink {
          fixed_remote: Some(peer_ext),
          ..link
        });
      }

      inner.pending_tcp_syn.push(PendingTcpSyn {
        node_id: self.node_id,
        ext_src,
        dst_ext: remote_sa,
        sock_id,
        peer_link: None,
        waker: None,
      });
    }

    let paired = poll_fn(|cx| {
      let mut inner = self.world.inner.borrow_mut();
      if let Some(pos) = inner
        .pending_tcp_syn
        .iter()
        .position(|p| p.sock_id == sock_id && p.peer_link.is_some())
      {
        let entry = inner.pending_tcp_syn.swap_remove(pos);
        if let Some(peer) = entry.peer_link {
          return Poll::Ready(Ok(peer));
        }
      }
      if inner.clock.now_us() >= deadline_us {
        if let Some(pos) = inner
          .pending_tcp_syn
          .iter()
          .position(|p| p.sock_id == sock_id)
        {
          inner.pending_tcp_syn.swap_remove(pos);
        }
        return Poll::Ready(Err(PunchError::Timeout));
      }
      inner.clock.schedule_wake(deadline_us, cx.waker());
      if let Some(entry) = inner
        .pending_tcp_syn
        .iter_mut()
        .find(|p| p.sock_id == sock_id)
      {
        entry.waker = Some(cx.waker().clone());
      }
      Poll::Pending
    })
    .await?;

    Ok(SimLink {
      fixed_remote: Some(paired),
      ..link
    })
  }

  async fn sleep(&self, dur: Duration) {
    let delta_us = u64::try_from(dur.as_micros()).unwrap_or(u64::MAX);
    let target_us = self
      .world
      .inner
      .borrow()
      .clock
      .now_us()
      .saturating_add(delta_us);
    poll_fn(|cx| {
      let mut inner = self.world.inner.borrow_mut();
      if inner.clock.now_us() >= target_us {
        Poll::Ready(())
      } else {
        inner.clock.schedule_wake(target_us, cx.waker());
        Poll::Pending
      }
    })
    .await;
  }

  fn now(&self) -> Instant {
    self.world.now()
  }

  fn reflected_addr(&self, link: &Self::Link) -> Option<LinkAddr> {
    Some(self.world.stun_reflect(link))
  }
}

/// Executes two single-threaded async futures over a [`SimWorld`] until both settle.
pub fn run_pair<A: Future, B: Future>(
  world: &SimWorld,
  a: A,
  b: B,
  max_sim_dur: Duration,
) -> Result<(A::Output, B::Output)> {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut a = pin!(a);
  let mut b = pin!(b);
  let mut out_a = None;
  let mut out_b = None;
  let max_us = u64::try_from(max_sim_dur.as_micros()).unwrap_or(u64::MAX);
  let start_us = world.inner.borrow().clock.now_us();

  for _ in 0..20_000 {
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
      return Ok((a_res, b_res));
    }
    if world.inner.borrow().clock.now_us().saturating_sub(start_us) > max_us {
      return Err(Error::Stalled);
    }
    if !world.step(5_000) {
      world
        .inner
        .borrow_mut()
        .clock
        .advance_by(Duration::from_millis(1));
    }
  }
  Err(Error::Stalled)
}

fn route_or_add_path(
  session: &mut MpSession,
  link_idx: usize,
  caps: LinkCaps,
  src: LinkAddr,
  now: Instant,
) -> Option<usize> {
  let idx16 = u16::try_from(link_idx).ok()?;
  for path_id in 0..session.path_li_len() {
    if session.path_bind(path_id) == Some((idx16, src)) {
      return Some(path_id);
    }
  }
  if session.path_li_len() < session.path_max()
    && (session.role() == Role::Server || session.is_known_peer(src))
  {
    return session.add_path_with_caps(idx16, src, caps, now).ok();
  }
  None
}

/// One client/server [`MpSession`] pair plus the links carrying its paths.
/// Several flows can share one [`SimWorld`] node (and thus one bottleneck
/// shaper) to model a dumbbell cross-traffic scenario.
pub struct SimFlow<'a> {
  pub cli: &'a mut MpSession,
  pub srv: &'a mut MpSession,
  pub cli_link_li: &'a [SimLink],
  pub srv_link_li: &'a [SimLink],
}

/// Pumps two sans-I/O [`MpSession`] endpoints over paired [`SimLink`] arrays in virtual time.
pub fn drive_sessions(
  world: &SimWorld,
  cli: &mut MpSession,
  srv: &mut MpSession,
  cli_link_li: &[SimLink],
  srv_link_li: &[SimLink],
  step: Duration,
) {
  let now = world.now();
  let wake = pump_pair(world, cli, srv, cli_link_li, srv_link_li, now, step);
  advance(world, Some(wake), step);
}

/// Pumps several session pairs that may share one bottleneck node, advancing
/// virtual time once per round so the queue is shared in arrival order.
pub fn drive_flow_li(world: &SimWorld, flow_li: &mut [SimFlow<'_>], step: Duration) {
  let now = world.now();
  let mut wake: Option<Instant> = None;
  for flow in flow_li.iter_mut() {
    let pair_wake = pump_pair(
      world,
      flow.cli,
      flow.srv,
      flow.cli_link_li,
      flow.srv_link_li,
      now,
      step,
    );
    wake = Some(wake.map_or(pair_wake, |cur| cur.min(pair_wake)));
  }
  advance(world, wake, step);
}

/// Drains inbound datagrams and emits one transmit round for a session pair,
/// returning the earliest timer either endpoint wants to wake on.
fn pump_pair(
  world: &SimWorld,
  cli: &mut MpSession,
  srv: &mut MpSession,
  cli_link_li: &[SimLink],
  srv_link_li: &[SimLink],
  now: Instant,
  step: Duration,
) -> Instant {
  for (link_idx, link) in cli_link_li.iter().enumerate() {
    while let Some((src, data, ecn)) = world.try_recv_meta(link) {
      if let Some(path_id) = route_or_add_path(cli, link_idx, link.meta.caps, src, now) {
        let _ = cli.on_datagram_bytes_ecn(path_id, data, ecn, now);
      }
    }
  }
  for (link_idx, link) in srv_link_li.iter().enumerate() {
    while let Some((src, data, ecn)) = world.try_recv_meta(link) {
      if let Some(path_id) = route_or_add_path(srv, link_idx, link.meta.caps, src, now) {
        let _ = srv.on_datagram_bytes_ecn(path_id, data, ecn, now);
      }
    }
  }

  let mut cli_bind: [Option<(u16, LinkAddr)>; 32] = [None; 32];
  let cli_cnt = cli.path_li_len().min(32);
  for (id, slot) in cli_bind.iter_mut().enumerate().take(cli_cnt) {
    *slot = cli.path_bind(id);
  }
  cli.poll_transmit(now, &mut |path_id, buf| {
    if let Some(Some((link_idx, remote))) = cli_bind.get(path_id)
      && let Some(link) = cli_link_li.get(usize::from(*link_idx))
    {
      let _ = world.send_packet(link.sock_id, remote, buf);
      buf.len()
    } else {
      0
    }
  });

  let mut srv_bind: [Option<(u16, LinkAddr)>; 32] = [None; 32];
  let srv_cnt = srv.path_li_len().min(32);
  for (id, slot) in srv_bind.iter_mut().enumerate().take(srv_cnt) {
    *slot = srv.path_bind(id);
  }
  srv.poll_transmit(now, &mut |path_id, buf| {
    if let Some(Some((link_idx, remote))) = srv_bind.get(path_id)
      && let Some(link) = srv_link_li.get(usize::from(*link_idx))
    {
      let _ = world.send_packet(link.sock_id, remote, buf);
      buf.len()
    } else {
      0
    }
  });

  let next_wake = [cli.next_timer(now), srv.next_timer(now)]
    .into_iter()
    .flatten()
    .min();
  now
    + next_wake.map_or(step, |t| {
      t.saturating_duration_since(now)
        .max(Duration::from_micros(100))
        .min(step)
    })
}

fn advance(world: &SimWorld, wake: Option<Instant>, step: Duration) {
  let step_dur = wake.map_or(step, |t| {
    t.saturating_duration_since(world.now())
      .max(Duration::from_micros(100))
      .min(step)
  });
  let step_us = u64::try_from(step_dur.as_micros()).unwrap_or(1000).max(100);
  if !world.step(step_us) {
    world.inner.borrow_mut().clock.advance_by(step_dur);
  }
}

fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: no-op vtable with null data pointer is never dereferenced.
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

const fn v4_link_addr(kind: LinkKind, ip: Ipv4Addr, port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(kind);
  let octets = ip.octets();
  addr.ip[12] = octets[0];
  addr.ip[13] = octets[1];
  addr.ip[14] = octets[2];
  addr.ip[15] = octets[3];
  addr.port_hint = port;
  addr
}
