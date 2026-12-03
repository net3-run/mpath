use std::{rc::Rc, result::Result as StdResult, time::Instant};

use hio::sync::AbortSource;
use mpath_core::{
  Error, Role, SessionState,
  wire::{CloseReason, Header, PacketKind},
};
use mpath_link::{AsyncLink, LinkAddr, LinkCaps};
use mpath_punch::PunchedPath;

use super::{Core, LinkSlot, rx::spawn_rx_task};
use crate::slab::SlabPage;

impl<L: AsyncLink<SlabPage> + 'static> Core<L> {
  pub(super) fn find_path(&self, link_idx: usize, remote: LinkAddr) -> Option<usize> {
    self.path_map.borrow().get(&(link_idx, remote)).copied()
  }

  fn alloc_link_slot(&self, link: L) -> StdResult<usize, (Error, L)> {
    let mut link_li = self.link_li.borrow_mut();
    let idx = link_li
      .iter()
      .position(Option::is_none)
      .unwrap_or(link_li.len());
    if u16::try_from(idx).is_err() {
      return Err((Error::NoPath, link));
    }
    let epoch = self.next_link_gen.get();
    self.next_link_gen.set(epoch.wrapping_add(1).max(1));
    let slot = LinkSlot {
      link: Rc::new(link),
      stop: Rc::new(AbortSource::new()),
      epoch,
    };
    if idx == link_li.len() {
      link_li.push(Some(slot));
    } else {
      link_li[idx] = Some(slot);
    }
    Ok(idx)
  }

  fn install_link_at(&self, link_idx: usize, link: L) {
    let epoch = self.next_link_gen.get();
    self.next_link_gen.set(epoch.wrapping_add(1).max(1));
    let slot = LinkSlot {
      link: Rc::new(link),
      stop: Rc::new(AbortSource::new()),
      epoch,
    };
    let mut link_li = self.link_li.borrow_mut();
    if link_idx < link_li.len() {
      if let Some(old) = link_li[link_idx].replace(slot) {
        old.stop.abort();
      }
    } else {
      link_li.resize_with(link_idx, || None);
      link_li.push(Some(slot));
    }
  }

  /// Marks every session path riding a dead carrier as lost and closes the carrier slot.
  pub(super) fn mark_link_path_lost(&self, link_idx: usize) {
    self.dead_link_li.borrow_mut().insert(link_idx);
    if let Some(old) = self
      .link_li
      .borrow_mut()
      .get_mut(link_idx)
      .and_then(Option::take)
    {
      old.stop.abort();
    }
    let path_id_li: Vec<usize> = self
      .bind_li
      .borrow()
      .iter()
      .enumerate()
      .filter_map(|(path_id, &(idx, _))| (idx == link_idx).then_some(path_id))
      .collect();
    if path_id_li.is_empty() {
      return;
    }
    {
      let mut bind_li = self.bind_li.borrow_mut();
      for &path_id in &path_id_li {
        if let Some(entry) = bind_li.get_mut(path_id) {
          *entry = (usize::MAX, entry.1);
        }
      }
    }
    self
      .path_map
      .borrow_mut()
      .retain(|&(idx, _), _| idx != link_idx);
    {
      let mut tx = self.tx.borrow_mut();
      for &path_id in &path_id_li {
        tx.retire_path(path_id);
      }
    }
    let now = Instant::now();
    let mut io = self.io.borrow_mut();
    for path_id in path_id_li {
      io.session.on_path_lost(path_id, now);
    }
    self.local_notify.notify_one();
  }

  fn register_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) -> Option<usize> {
    if self.dead_link_li.borrow().contains(&link_idx) {
      return None;
    }
    let idx16 = u16::try_from(link_idx).ok()?;
    let (caps, mtu) = self
      .link_li
      .borrow()
      .get(link_idx)
      .and_then(Option::as_ref)
      .map_or((LinkCaps::NONE, 0), |s| {
        let meta = s.link.meta();
        (meta.caps, meta.mtu)
      });
    let path_id = self
      .io
      .borrow_mut()
      .session
      .add_path_with_meta(idx16, remote, caps, mtu, now)
      .ok()?;
    let mut bind_li = self.bind_li.borrow_mut();
    if path_id == bind_li.len() {
      bind_li.push((link_idx, remote));
    } else if path_id < bind_li.len() {
      bind_li[path_id] = (link_idx, remote);
    }
    self
      .path_map
      .borrow_mut()
      .insert((link_idx, remote), path_id);
    Some(path_id)
  }

  /// Path id for `(link_idx, src)`; validates header/conv before path creation
  /// and migrates NAT-rebound peers in place.
  pub(super) fn route(
    &self,
    link_idx: usize,
    src: LinkAddr,
    data: &[u8],
    now: Instant,
  ) -> Option<usize> {
    if self.dead_link_li.borrow().contains(&link_idx) {
      return None;
    }
    if let Some(path_id) = self.find_path(link_idx, src) {
      return Some(path_id);
    }
    let header = Header::decode_slice(data).ok()?;
    let (role, session_state, conv, known_peer, path_cnt, path_max) = {
      let io = self.io.borrow();
      let session = &io.session;
      (
        session.role(),
        session.state(),
        session.conv(),
        session.is_known_peer(src),
        session.path_li_len(),
        session.path_max(),
      )
    };
    let header_ok = match session_state {
      SessionState::Closed(_) => false,
      SessionState::Handshaking => role == Role::Server && header.kind == PacketKind::Hello,
      SessionState::Active => {
        (role == Role::Server && header.kind == PacketKind::Hello) || header.conv_id == conv
      }
    };
    if !header_ok {
      return None;
    }
    if matches!(session_state, SessionState::Active) && header.conv_id == conv {
      let matched = self
        .io
        .borrow()
        .session
        .find_rebind_path(link_idx, src, header.path_slot);
      if let Some((old_id, old_remote)) = matched {
        if let Some(entry) = self.bind_li.borrow_mut().get_mut(old_id) {
          *entry = (link_idx, src);
        }
        {
          let mut map = self.path_map.borrow_mut();
          map.remove(&(link_idx, old_remote));
          map.insert((link_idx, src), old_id);
        }
        self.io.borrow_mut().session.rebind_path(old_id, src, now);
        return Some(old_id);
      }
    }
    if path_cnt >= path_max || (role != Role::Server && !known_peer) {
      return None;
    }
    self.register_path(link_idx, src, now)
  }

  fn try_add_path(&self, link_idx: usize, remote: LinkAddr, now: Instant) {
    if self.find_path(link_idx, remote).is_some() {
      return;
    }
    let _ = self.register_path(link_idx, remote, now);
  }

  /// Expands to peer-advertised ports after establishment.
  pub(super) fn expand(&self, now: Instant) {
    let base = self.bind_li.borrow().first().map(|(_, remote)| *remote);
    let Some(base) = base else {
      return;
    };
    let link_cnt = self.link_li.borrow().len();
    let pair_li = self
      .io
      .borrow_mut()
      .session
      .plan_peer_port_expansion(base, link_cnt);
    let dead = self.dead_link_li.borrow();
    for (link_idx, remote) in pair_li {
      if dead.contains(&link_idx) {
        continue;
      }
      self.try_add_path(link_idx, remote, now);
    }
  }
}

/// Hot-adds a newly punched link to a live reactor core, retiring an inactive
/// slot at `path_max` so roaming survives past `PATH_MAX` with bounded fds.
pub(crate) fn add_punched_path<L: AsyncLink<SlabPage> + 'static>(
  core: &Rc<Core<L>>,
  path: PunchedPath<L>,
) -> StdResult<usize, Error> {
  if core.stop.is_aborted() {
    return Err(Error::Closed(CloseReason::Normal));
  }
  let meta = path.link.meta();
  let caps = meta.caps;
  let mtu = meta.mtu;
  let remote = path.remote;
  let now = Instant::now();

  let at_cap = {
    let io = core.io.borrow();
    io.session.path_li_len() >= io.session.path_max()
  };
  if !at_cap {
    let link_idx = match core.alloc_link_slot(path.link) {
      Ok(idx) => idx,
      Err((err, _)) => return Err(err),
    };
    let idx16 = u16::try_from(link_idx).map_err(|_| Error::NoPath)?;
    let add_res = {
      let mut io = core.io.borrow_mut();
      io.session.register_peer_addr(remote);
      io.session.add_path_with_meta(idx16, remote, caps, mtu, now)
    };
    let path_id = match add_res {
      Ok(id) => id,
      Err(err) => {
        if let Some(slot) = core
          .link_li
          .borrow_mut()
          .get_mut(link_idx)
          .and_then(Option::take)
        {
          slot.stop.abort();
        }
        return Err(err);
      }
    };
    core.dead_link_li.borrow_mut().remove(&link_idx);
    core.tx.borrow_mut().ensure_path(path_id);
    {
      let mut bind_li = core.bind_li.borrow_mut();
      if path_id == bind_li.len() {
        bind_li.push((link_idx, remote));
      } else if path_id < bind_li.len() {
        bind_li[path_id] = (link_idx, remote);
      }
    }
    core
      .path_map
      .borrow_mut()
      .insert((link_idx, remote), path_id);
    spawn_rx_task(Rc::clone(core), link_idx);
    core.local_notify.notify_waiter_li();
    return Ok(path_id);
  }

  let retired = {
    let mut io = core.io.borrow_mut();
    io.session.retire_stale_path(now).ok_or(Error::NoPath)?
  };
  let old_link_idx = usize::from(retired.link_idx);
  let old_link_shared = core
    .bind_li
    .borrow()
    .iter()
    .enumerate()
    .any(|(id, &(idx, _))| id != retired.path_id && idx == old_link_idx);

  // Clean up old routing/TX state for `retired.path_id` immediately so any
  // subsequent slot allocation or session error cannot leave stale bindings.
  core
    .path_map
    .borrow_mut()
    .remove(&(old_link_idx, retired.remote));
  core.tx.borrow_mut().retire_path(retired.path_id);
  if let Some(entry) = core.bind_li.borrow_mut().get_mut(retired.path_id) {
    *entry = (usize::MAX, entry.1);
  }

  let new_link_idx = if !old_link_shared {
    core.install_link_at(old_link_idx, path.link);
    old_link_idx
  } else {
    match core.alloc_link_slot(path.link) {
      Ok(idx) => idx,
      Err((err, _)) => return Err(err),
    }
  };
  let idx16 = u16::try_from(new_link_idx).map_err(|_| Error::NoPath)?;
  {
    let mut io = core.io.borrow_mut();
    io.session.register_peer_addr(remote);
    if let Err(err) = io
      .session
      .add_path_at(retired.path_id, idx16, remote, caps, mtu, now)
    {
      if let Some(slot) = core
        .link_li
        .borrow_mut()
        .get_mut(new_link_idx)
        .and_then(Option::take)
      {
        slot.stop.abort();
      }
      return Err(err);
    }
  }

  core.dead_link_li.borrow_mut().remove(&new_link_idx);
  {
    let mut bind_li = core.bind_li.borrow_mut();
    if retired.path_id < bind_li.len() {
      bind_li[retired.path_id] = (new_link_idx, remote);
    }
  }
  core
    .path_map
    .borrow_mut()
    .insert((new_link_idx, remote), retired.path_id);
  spawn_rx_task(Rc::clone(core), new_link_idx);
  core.local_notify.notify_waiter_li();
  Ok(retired.path_id)
}
