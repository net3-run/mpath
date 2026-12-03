use std::{future::poll_fn, mem, task::Poll};

use bytes::Bytes;
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkMeta, OwnedBuf, Result as LinkResult, RxMeta,
};

use super::SimWorld;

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

/// Simulated UDP/TCP socket implementing [`AsyncLink<SimPage>`].
#[derive(Clone)]
pub struct SimLink {
  pub(super) world: SimWorld,
  pub(super) sock_id: usize,
  pub(super) meta: LinkMeta,
  pub(super) fixed_remote: Option<LinkAddr>,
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
        (Ok(RxMeta::plain(len, src, 0, ecn)), buf)
      }
      Err(err) => (Err(err), buf),
    }
  }
}
