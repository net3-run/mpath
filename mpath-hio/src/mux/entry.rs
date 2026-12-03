use std::{collections::VecDeque, rc::Rc, time::Instant};

use hio::sync::AbortSource;
use ihash::HashMap;
use mpath_core::{
  MpSession, SessionState, TxSink,
  wire::{Header, PacketKind},
};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey, ReplayTable, SENDER_SEQ_MASK};

use crate::{
  session_drive::{PathTxState, SessionIo},
  slab::{LocalSlabPool, SlabPage},
  tcp::TcpLink,
  udp::HioUdpLink,
};

#[derive(Clone)]
pub(super) enum MuxTarget {
  Udp { link: Rc<HioUdpLink> },
  Tcp { link: Rc<TcpLink> },
}

/// Reserves the next server transmit sequence. The 40-bit space must never
/// wrap: reusing a nonce with the session key would leak the keystream.
#[inline]
pub(super) fn take_tx_ctr(ctr: &mut u64) -> Option<u64> {
  let cur = *ctr;
  if cur & SENDER_SEQ_MASK == SENDER_SEQ_MASK {
    return None;
  }
  *ctr = cur + 1;
  Some(cur)
}

pub(super) struct ObfsMuxTxSink<'a> {
  pub pool: &'a LocalSlabPool,
  pub key: &'a ObfsKey,
  pub tx_ctr: &'a mut u64,
  pub tx: &'a mut PathTxState,
  pub bind_li: &'a [(MuxTarget, LinkAddr)],
  pub staged: Option<SlabPage>,
  pub did_tx: bool,
  pub exhausted: bool,
}

impl TxSink for ObfsMuxTxSink<'_> {
  #[inline]
  fn acquire(&mut self, path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let link_head: usize = match self.bind_li.get(path_id) {
      Some((MuxTarget::Tcp { link }, _)) => AsyncLink::<SlabPage>::tx_headroom(link.as_ref()),
      _ => 0,
    };
    let total_cap = link_head.checked_add(OBFS_HDR_LEN)?.checked_add(cap)?;
    let mut page = self.pool.take_for(total_cap)?;
    page.reserve_head(link_head + OBFS_HDR_LEN, cap);
    self.staged = Some(page);
    self.staged.as_mut().map(SlabPage::as_mut_slice)
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    let Some(mut page) = self.staged.take() else {
      return false;
    };
    page.truncate(len);
    if !page.unadvance(OBFS_HDR_LEN) {
      return false;
    }
    let Some(ctr) = take_tx_ctr(self.tx_ctr) else {
      self.exhausted = true;
      return false;
    };
    let Ok(total) = self.key.seal_in_place(false, ctr, page.as_mut_slice(), len) else {
      return false;
    };
    page.truncate(total);
    self.tx.ensure_path(path_id);
    self.tx.bucket_li[path_id].push_back(page);
    self.did_tx = true;
    true
  }

  #[inline]
  fn abort(&mut self, _path_id: usize) {
    self.staged = None;
  }
}

/// Routing state reused across the segments of one coalesced GRO receive.
#[derive(Default)]
pub(super) struct UdpSegRx {
  pub sid: u64,
  pub path_id: Option<usize>,
}

/// Lookup context for one inbound UDP datagram or GRO run.
pub(super) struct UdpRx {
  pub cache: UdpSegRx,
  pub udp_idx: usize,
  pub link: Rc<HioUdpLink>,
  pub src: LinkAddr,
  pub ecn: u8,
  pub now: Instant,
}

pub(super) struct MuxEntry {
  pub key: ObfsKey,
  pub rx_replay: ReplayTable,
  pub attach_ctr_li: VecDeque<u64>,
  pub io: SessionIo,
  pub tx: PathTxState,
  pub tx_ctr: u64,
  pub bind_li: Vec<(MuxTarget, LinkAddr)>,
  pub attached_stop_li: Vec<Option<Rc<AbortSource>>>,
  pub udp_path_map: HashMap<(usize, LinkAddr), usize>,
  pub session_stop: Rc<AbortSource>,
  pub close_tx: super::super::shard::CloseTx,
  pub dirty: bool,
  pub timer_slot: u32,
  /// TCP attach slots reserved before the ACK write completes.
  pub tcp_reserved: usize,
}

impl MuxEntry {
  pub fn session(&self) -> &MpSession {
    &self.io.session
  }

  pub fn register_udp_path(
    &mut self,
    udp_idx: usize,
    link: Rc<HioUdpLink>,
    src: LinkAddr,
    now: Instant,
  ) -> Option<usize> {
    self.register_udp_path_with_id(udp_idx, udp_idx, link, src, now)
  }

  pub fn set_attached_stop(&mut self, path_id: usize, stop: Option<Rc<AbortSource>>) {
    if path_id >= self.attached_stop_li.len() {
      self.attached_stop_li.resize_with(path_id + 1, || None);
    }
    if let Some(prev) = self.attached_stop_li[path_id].take() {
      prev.abort();
    }
    self.attached_stop_li[path_id] = stop;
  }

  #[inline]
  fn rebind_udp_slot(
    &mut self,
    path_id: usize,
    udp_idx: usize,
    link: &Rc<HioUdpLink>,
    old_key: Option<(usize, LinkAddr)>,
    src: LinkAddr,
  ) {
    if let Some(key) = old_key {
      self.udp_path_map.remove(&key);
    }
    if let Some(entry) = self.bind_li.get_mut(path_id) {
      *entry = (
        MuxTarget::Udp {
          link: Rc::clone(link),
        },
        src,
      );
    }
    self.udp_path_map.insert((udp_idx, src), path_id);
  }

  pub fn register_udp_path_with_id(
    &mut self,
    map_idx: usize,
    id_hint: usize,
    link: Rc<HioUdpLink>,
    src: LinkAddr,
    now: Instant,
  ) -> Option<usize> {
    // Inbound TCP attaches reserve their slot while the ACK is in flight; a
    // concurrent UDP roam must not consume the capacity they already own.
    if self.io.session.path_li_len() + self.tcp_reserved >= self.io.session.path_max() {
      return None;
    }
    let idx16 = u16::try_from(id_hint).ok()?;
    let meta = link.meta();
    let mtu = meta.mtu.saturating_sub(OBFS_HDR_LEN as u16);
    self.io.session.register_peer_addr(src);
    let path_id = self
      .io
      .session
      .add_path_with_meta(idx16, src, meta.caps, mtu, now)
      .ok()?;
    self.tx.ensure_path(path_id);
    if path_id == self.bind_li.len() {
      self.bind_li.push((MuxTarget::Udp { link }, src));
    } else if path_id < self.bind_li.len() {
      self.bind_li[path_id] = (MuxTarget::Udp { link }, src);
    }
    self.udp_path_map.insert((map_idx, src), path_id);
    Some(path_id)
  }

  pub fn route_udp(
    &mut self,
    udp_idx: usize,
    link: &Rc<HioUdpLink>,
    src: LinkAddr,
    plain: &[u8],
    now: Instant,
  ) -> Option<usize> {
    if let Some(path_id) = self.udp_path_map.get(&(udp_idx, src)).copied() {
      return Some(path_id);
    }
    let header = Header::decode_slice(plain).ok()?;
    match self.io.session.state() {
      SessionState::Closed(_) => return None,
      SessionState::Handshaking => {
        if header.kind != PacketKind::Hello {
          return None;
        }
      }
      SessionState::Active => {
        if header.conv_id != self.io.session.conv() {
          return None;
        }
        if let Some((old_id, old_remote)) =
          self
            .io
            .session
            .find_rebind_path(udp_idx, src, header.path_slot)
        {
          self.rebind_udp_slot(old_id, udp_idx, link, Some((udp_idx, old_remote)), src);
          self.io.session.rebind_path(old_id, src, now);
          return Some(old_id);
        }
      }
    }
    if self.io.session.path_li_len() + self.tcp_reserved < self.io.session.path_max() {
      return self.register_udp_path(udp_idx, Rc::clone(link), src, now);
    }
    if self.io.session.is_active() {
      if let Some(retired) = self.io.session.retire_stale_path(now)
        && let Ok(idx16) = u16::try_from(udp_idx)
      {
        let meta = link.meta();
        let mtu = meta.mtu.saturating_sub(OBFS_HDR_LEN as u16);
        if self
          .io
          .session
          .add_path_at(retired.path_id, idx16, src, meta.caps, mtu, now)
          .is_ok()
        {
          self.set_attached_stop(retired.path_id, None);
          self.tx.retire_path(retired.path_id);
          self.rebind_udp_slot(
            retired.path_id,
            udp_idx,
            link,
            Some((usize::from(retired.link_idx), retired.remote)),
            src,
          );
          return Some(retired.path_id);
        }
      }
      // Single-path fallback when `path_max == 1` (`retire_stale_path` preserves
      // the sole path): rebind the shared pool slot instead of dropping roams.
      if self.io.session.path_max() == 1
        && let Some((&old_key, &old_id)) = self
          .udp_path_map
          .iter()
          .find(|&(&(map_idx, _), _)| map_idx < 0x4000)
      {
        self.rebind_udp_slot(old_id, udp_idx, link, Some(old_key), src);
        self.io.session.rebind_path(old_id, src, now);
        return Some(old_id);
      }
    }
    None
  }

  pub fn attach_tcp_path(&mut self, link: Rc<TcpLink>, now: Instant) -> Option<usize> {
    if self.io.session.path_li_len() + self.tcp_reserved >= self.io.session.path_max() {
      return None;
    }
    self.attach_tcp_path_locked(link, now)
  }

  /// Attaches a TCP path that already owns one `tcp_reserved` slot, consuming
  /// the reservation so no other attach or UDP append can take it first.
  pub fn attach_tcp_path_reserved(&mut self, link: Rc<TcpLink>, now: Instant) -> Option<usize> {
    self.tcp_reserved = self.tcp_reserved.saturating_sub(1);
    self.attach_tcp_path_locked(link, now)
  }

  fn attach_tcp_path_locked(&mut self, link: Rc<TcpLink>, now: Instant) -> Option<usize> {
    let idx16 = u16::try_from(0x8000usize.saturating_add(self.bind_li.len())).ok()?;
    let meta = link.meta();
    let mtu = meta.mtu.saturating_sub(OBFS_HDR_LEN as u16);
    let remote = *link.remote_addr();
    self.io.session.register_peer_addr(remote);
    let path_id = self
      .io
      .session
      .add_path_with_meta(idx16, remote, meta.caps, mtu, now)
      .ok()?;
    self.tx.ensure_path(path_id);
    if path_id == self.bind_li.len() {
      self.bind_li.push((MuxTarget::Tcp { link }, remote));
    } else if path_id < self.bind_li.len() {
      self.bind_li[path_id] = (MuxTarget::Tcp { link }, remote);
    }
    Some(path_id)
  }
}
