use std::{rc::Rc, time::Instant};

use bytes::{Buf, BytesMut};
use hio::spawn_local;
use ihash::HashMap;
use mpath_core::wire::CloseReason;
use mpath_link::{AsyncLink, LinkAddr, RxMeta};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};
use mpath_punch::{PUNCH_PKT_LEN, PunchPacket, PunchProbeKind};

use super::{
  entry::{MuxEntry, UdpRx, UdpSegRx, take_tx_ctr},
  inner::MuxInner,
};
use crate::{slab::SlabPage, udp::HioUdpLink};

struct RoutedSeg<'m> {
  entry: &'m mut MuxEntry,
  sid: u64,
  path_id: usize,
  plain_start: usize,
  plain_len: usize,
}

impl MuxInner {
  #[expect(
    clippy::too_many_arguments,
    reason = "punch reply needs link, source, clock, entry, sid, and packet"
  )]
  fn reply_punch_ping(
    self: &Rc<Self>,
    link: &Rc<HioUdpLink>,
    src: LinkAddr,
    now: Instant,
    entry: &mut MuxEntry,
    sid: u64,
    punch: PunchPacket,
  ) {
    if punch.kind != PunchProbeKind::Ping {
      return;
    }
    let pong = punch.pong(sid);
    let Some(ctr) = take_tx_ctr(&mut entry.tx_ctr) else {
      entry.io.session.close(CloseReason::Shutdown, now);
      return;
    };
    let key = entry.key;
    let mut resp = [0u8; OBFS_HDR_LEN + PUNCH_PKT_LEN];
    if pong.encode_to(&mut resp[OBFS_HDR_LEN..]).is_ok()
      && let Ok(n) = key.seal_in_place(false, ctr, &mut resp, PUNCH_PKT_LEN)
      && link.try_send_to(&src, &resp[..n]).is_none()
      && let Some(mut reply_page) = self.pool.take_for(n)
    {
      reply_page.copy_from(&resp[..n]);
      let link_c = Rc::clone(link);
      spawn_local(async move {
        let (_, _ret) = link_c.send_to(&src, reply_page).await;
      })
      .detach();
    }
  }

  fn open_and_route_udp<'m>(
    self: &Rc<Self>,
    map: &'m mut HashMap<u64, MuxEntry>,
    rx: &mut UdpRx,
    seg: &mut [u8],
  ) -> Option<RoutedSeg<'m>> {
    let Some(sid) = ObfsKey::peek_session_id(seg) else {
      rx.cache.path_id = None;
      return None;
    };
    let Some(entry) = map.get_mut(&sid) else {
      rx.cache.path_id = None;
      return None;
    };
    let total = seg.len();
    let Ok(plain) = entry
      .key
      .open_in_place_table(seg, true, &mut entry.rx_replay)
    else {
      rx.cache.path_id = None;
      return None;
    };
    let plain_len = plain.len();
    let plain_start = total.saturating_sub(plain_len);
    if plain_len == PUNCH_PKT_LEN
      && let Ok(punch) = PunchPacket::decode_verify(plain)
    {
      self.reply_punch_ping(&rx.link, rx.src, rx.now, entry, sid, punch);
      return None;
    }

    let path_id = match rx.cache.path_id {
      Some(path_id) if rx.cache.sid == sid => path_id,
      _ => {
        rx.cache.sid = sid;
        match entry.route_udp(rx.udp_idx, &rx.link, rx.src, plain, rx.now) {
          Some(path_id) => {
            rx.cache.path_id = Some(path_id);
            path_id
          }
          None => {
            rx.cache.path_id = None;
            return None;
          }
        }
      }
    };
    Some(RoutedSeg {
      entry,
      sid,
      path_id,
      plain_start,
      plain_len,
    })
  }

  fn process_udp_segment(
    self: &Rc<Self>,
    map: &mut HashMap<u64, MuxEntry>,
    rx: &mut UdpRx,
    seg: &mut [u8],
    arena: &mut BytesMut,
  ) {
    let Some(routed) = self.open_and_route_udp(map, rx, seg) else {
      return;
    };
    routed.entry.io.deliver_plain(
      routed.path_id,
      &seg[routed.plain_start..routed.plain_start + routed.plain_len],
      rx.ecn,
      arena,
      rx.now,
    );
    Self::enqueue_dirty_locked(routed.sid, routed.entry, &self.dirty_q);
  }

  fn process_udp_segment_bytes(
    self: &Rc<Self>,
    map: &mut HashMap<u64, MuxEntry>,
    rx: &mut UdpRx,
    mut seg: BytesMut,
  ) {
    let Some(routed) = self.open_and_route_udp(map, rx, seg.as_mut()) else {
      return;
    };
    seg.advance(routed.plain_start);
    seg.truncate(routed.plain_len);
    routed
      .entry
      .io
      .deliver_plain_bytes(routed.path_id, seg.freeze(), rx.ecn, rx.now);
    Self::enqueue_dirty_locked(routed.sid, routed.entry, &self.dirty_q);
  }

  pub fn handle_inbound_udp_bytes(
    self: &Rc<Self>,
    udp_idx: usize,
    meta: RxMeta,
    mut bytes: BytesMut,
    now: Instant,
  ) {
    let Some(link) = self.udp_li.get(udp_idx).cloned() else {
      return;
    };
    let seg_len = usize::from(meta.gso_seg);
    let mut map = self.entry_map.borrow_mut();
    let mut rx = UdpRx {
      cache: UdpSegRx::default(),
      udp_idx,
      link,
      src: meta.src,
      ecn: meta.ecn,
      now,
    };
    if seg_len > 0 && bytes.len() > seg_len {
      while !bytes.is_empty() {
        let take = seg_len.min(bytes.len());
        let seg = bytes.split_to(take);
        self.process_udp_segment_bytes(&mut map, &mut rx, seg);
      }
    } else {
      self.process_udp_segment_bytes(&mut map, &mut rx, bytes);
    }
  }

  pub fn handle_inbound_udp(
    self: &Rc<Self>,
    udp_idx: usize,
    meta: RxMeta,
    mut page: SlabPage,
    now: Instant,
  ) {
    let Some(link) = self.udp_li.get(udp_idx).cloned() else {
      return;
    };
    let seg_len = usize::from(meta.gso_seg);
    let mut map = self.entry_map.borrow_mut();
    let mut arena = self.rx_arena.borrow_mut();
    let mut rx = UdpRx {
      cache: UdpSegRx::default(),
      udp_idx,
      link,
      src: meta.src,
      ecn: meta.ecn,
      now,
    };
    let slice = page.as_mut_slice();
    if seg_len > 0 && slice.len() > seg_len {
      for seg in slice.chunks_mut(seg_len) {
        self.process_udp_segment(&mut map, &mut rx, seg, &mut arena);
      }
    } else {
      self.process_udp_segment(&mut map, &mut rx, slice, &mut arena);
    }
  }
}
