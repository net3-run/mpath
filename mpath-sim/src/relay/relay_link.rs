use std::marker::PhantomData;

use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkMeta, OwnedBuf, Result as LinkResult,
};

use super::channel_data::{CHANNEL_HDR_LEN, ChannelDataHdr};

/// Multiplexed relay wrapper speaking 4-byte `ChannelData` over any [`AsyncLink<B>`].
pub struct RelayLink<L, B> {
  inner: L,
  relay_addr: LinkAddr,
  peer_addr: LinkAddr,
  channel: u16,
  meta: LinkMeta,
  _buf: PhantomData<fn() -> B>,
}

impl<L, B> RelayLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  /// Wraps `inner`, multiplexing traffic for `peer_addr` over `relay_addr` with `channel`.
  #[must_use]
  pub fn new(inner: L, relay_addr: LinkAddr, peer_addr: LinkAddr, channel: u16) -> Self {
    let inner_meta = inner.meta();
    let mut caps = inner_meta.caps;
    caps.insert(LinkCaps::MULTIPLEX_RELAY);
    let meta = LinkMeta {
      id: inner_meta.id,
      kind: inner_meta.kind,
      caps,
      mtu: inner_meta
        .mtu
        .saturating_sub(u16::try_from(CHANNEL_HDR_LEN).unwrap_or(4)),
      gso_max_seg: 1,
      local: inner_meta.local,
    };
    Self {
      inner,
      relay_addr,
      peer_addr,
      channel,
      meta,
      _buf: PhantomData,
    }
  }

  #[must_use]
  pub const fn channel(&self) -> u16 {
    self.channel
  }

  #[must_use]
  pub const fn relay_addr(&self) -> &LinkAddr {
    &self.relay_addr
  }

  #[must_use]
  pub fn inner(&self) -> &L {
    &self.inner
  }

  #[must_use]
  pub fn into_inner(self) -> L {
    self.inner
  }
}

impl<L, B> AsyncLink<B> for RelayLink<L, B>
where
  L: AsyncLink<B>,
  B: OwnedBuf,
{
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, mut buf: B) -> (LinkResult<usize>, B) {
    let payload_len = buf.as_slice().len();
    let Ok(len16) = u16::try_from(payload_len) else {
      return (
        Err(LinkError::MsgTooLarge {
          max: usize::from(u16::MAX),
          got: payload_len,
        }),
        buf,
      );
    };
    let mut hdr = [0u8; CHANNEL_HDR_LEN];
    let _ = ChannelDataHdr {
      channel: self.channel,
      len: len16,
    }
    .encode_to(&mut hdr);
    if !buf.ensure_cap(payload_len.saturating_add(CHANNEL_HDR_LEN)) || !buf.prepend(&hdr) {
      return (
        Err(LinkError::MsgTooLarge {
          max: buf.capacity(),
          got: payload_len.saturating_add(CHANNEL_HDR_LEN),
        }),
        buf,
      );
    }

    let (res, returned) = self.inner.send_to(&self.relay_addr, buf).await;
    let out = res.map(|sent| sent.saturating_sub(CHANNEL_HDR_LEN));
    (out, returned)
  }

  async fn recv_from(&self, mut buf: B) -> (LinkResult<(usize, LinkAddr)>, B) {
    loop {
      let (res, returned) = self.inner.recv_from(buf).await;
      buf = returned;
      match res {
        Ok((n, _src)) => {
          let frame = &buf.as_slice()[..n.min(buf.as_slice().len())];
          let Ok((hdr, payload)) = ChannelDataHdr::decode_from(frame) else {
            continue;
          };
          if hdr.channel != self.channel {
            continue;
          }
          let plen = payload.len();
          buf.copy_within_front(CHANNEL_HDR_LEN, CHANNEL_HDR_LEN + plen);
          return (Ok((plen, self.peer_addr)), buf);
        }
        Err(err) => return (Err(err), buf),
      }
    }
  }
}
