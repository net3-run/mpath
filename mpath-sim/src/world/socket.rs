use std::{
  cmp::Reverse,
  collections::VecDeque,
  io::{Error as IoError, ErrorKind},
  net::IpAddr,
  task::Waker,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_codec::Reader;
use mpath_core::wire::Header;
use mpath_link::{
  Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, Result as LinkResult,
};

use super::{
  MTU_TCP, MTU_UDP, STUN_ADDR_V4, SimWorld,
  inner::{InflightPkt, SimPacketTrace},
  link::SimLink,
  v4_link_addr,
};
use crate::{
  dur_to_us,
  error::{Error, Result},
  ipv4_or_unspec,
  profile::{ChannelShaper, LinkProfile},
};

pub(super) struct SimSocket {
  pub(super) node_id: usize,
  pub(super) local_port: u16,
  pub(super) is_tcp: bool,
  pub(super) closed: bool,
  pub(super) inbox: VecDeque<(LinkAddr, Bytes, u8)>,
  pub(super) rx_waker: Option<Waker>,
  pub(super) shaper: Option<ChannelShaper>,
}

impl SimWorld {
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
      let mut found = None;
      for _ in 30000..=60000 {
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
          found = Some(cand);
          break;
        }
      }
      found.ok_or_else(|| Error::Link(LinkError::Io(IoError::from(ErrorKind::AddrInUse))))?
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
    v4_link_addr(link.meta.kind, ipv4_or_unspec(ext.ip()), ext.port())
  }

  /// Sends one payload directly from `link` toward `dst` without awaiting.
  pub fn send_via(&self, link: &SimLink, dst: &LinkAddr, payload: &[u8]) -> LinkResult<usize> {
    self.send_packet(link.sock_id, dst, payload)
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
    let mut waker_li = Vec::new();
    {
      let mut inner = self.inner.borrow_mut();
      let target_us = inner.clock.now_us().saturating_add(dur_to_us(dur));
      inner.clock.advance_to_collect(target_us, &mut waker_li);
    }
    for waker in waker_li {
      waker.wake();
    }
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
    let Some(sock) = inner.sock_li.get(sock_id) else {
      return Err(LinkError::Closed);
    };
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
      let mut r = Reader::new(&payload);
      if let Ok(hdr) = Header::decode(&mut r) {
        trace.push(SimPacketTrace {
          node_id: src_node,
          kind: hdr.kind,
          pkt_seq: hdr.pkt_seq,
          len: payload.len(),
        });
      }
    }

    let delivery = if let Some(shaper) = inner.sock_li[sock_id].shaper.as_mut() {
      shaper.schedule_packet(now_us, byte_len, !is_tcp, &mut inner.rng)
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
    let ext_src_link = v4_link_addr(kind, ipv4_or_unspec(ext_src.ip()), ext_src.port());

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
    let mut waker_li = Vec::new();
    {
      let mut inner = self.inner.borrow_mut();
      let next_pkt_us = inner.inflight.peek().map(|r| r.0.deliver_us);
      let next_timer_us = inner.clock.next_wake_us();
      let cur = inner.clock.now_us();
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
      inner.clock.advance_to_collect(capped, &mut waker_li);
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
}
