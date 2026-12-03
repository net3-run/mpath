use std::{
  future::poll_fn,
  io::{Error as IoError, ErrorKind},
  net::{IpAddr, SocketAddr},
  task::{Poll, Waker},
  time::{Duration, Instant},
};

use mpath_link::{Error as LinkError, LinkAddr, LinkKind};
use mpath_punch::{Error as PunchError, PunchHost, Result as PunchResult};

use super::{SimLink, SimPage, SimWorld, v4_link_addr};
use crate::{dur_to_us, ipv4_or_unspec};

pub(super) struct PendingTcpSyn {
  pub(super) node_id: usize,
  pub(super) ext_src: SocketAddr,
  pub(super) dst_ext: SocketAddr,
  pub(super) sock_id: usize,
  pub(super) peer_link: Option<LinkAddr>,
  pub(super) waker: Option<Waker>,
}

impl SimWorld {
  /// Builds a punch host view pinned to `node_id`.
  #[must_use]
  pub fn host(&self, node_id: usize) -> SimPunchHost {
    SimPunchHost {
      world: self.clone(),
      node_id,
    }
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
      .saturating_add(dur_to_us(timeout));

    // Register SYN egress through local NAT, then wait for matching peer SYN.
    {
      let mut guard = self.world.inner.borrow_mut();
      let inner = &mut *guard;
      let ext_src =
        inner.node_li[self.node_id]
          .nat
          .on_outbound(local_port, true, remote_sa, &mut inner.rng);

      let dst_ip = ipv4_or_unspec(remote_sa.ip());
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
          ipv4_or_unspec(peer.ext_src.ip()),
          peer.ext_src.port(),
        );
        let me_ext = v4_link_addr(
          LinkKind::TcpV4,
          ipv4_or_unspec(ext_src.ip()),
          ext_src.port(),
        );
        peer.peer_link = Some(me_ext);
        let w = peer.waker.take();
        inner.pending_tcp_syn.push(peer);
        drop(guard);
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
        if let Some(sock) = inner.sock_li.get_mut(sock_id) {
          sock.closed = true;
        }
        if inner.sock_by_addr.get(&(self.node_id, true, local_port)) == Some(&sock_id) {
          inner.sock_by_addr.remove(&(self.node_id, true, local_port));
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
    let delta_us = dur_to_us(dur);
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
