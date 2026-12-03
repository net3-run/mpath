use std::{
  collections::VecDeque,
  mem,
  rc::Rc,
  result::Result as StdResult,
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use hio::chan::{TryRecvErr, TrySendErr};
use mpath_core::{
  Chunk, Error, MpSession, SessionState,
  wire::{CloseReason, PacketKind},
};

use super::{
  driver::ConnView,
  pump::{RX_ARENA_CAP, close_due, tx_drained},
  shard::{ChunkTx, CmdRx, DgramTx, ShardCmd},
  slab::SlabPage,
};

/// Per-path outbound slab queues, detached-flush busy flags, and slot generations.
pub(crate) struct PathTxState {
  pub bucket_li: Vec<VecDeque<SlabPage>>,
  pub busy_li: Vec<bool>,
  pub gen_li: Vec<u64>,
}

impl PathTxState {
  #[must_use]
  pub fn new(link_cnt: usize) -> Self {
    Self {
      bucket_li: Vec::new(),
      busy_li: vec![false; link_cnt],
      gen_li: vec![0; link_cnt],
    }
  }

  pub fn ensure_path(&mut self, path_id: usize) {
    if self.bucket_li.len() <= path_id {
      self.bucket_li.resize_with(path_id + 1, VecDeque::new);
    }
    if self.busy_li.len() <= path_id {
      self.busy_li.resize(path_id + 1, false);
    }
    if self.gen_li.len() <= path_id {
      self.gen_li.resize(path_id + 1, 0);
    }
  }

  pub fn retire_path(&mut self, path_id: usize) {
    self.drain_bucket(path_id);
    self.ensure_path(path_id);
    self.busy_li[path_id] = false;
    self.gen_li[path_id] = self.gen_li[path_id].wrapping_add(1);
  }

  pub fn drain_bucket(&mut self, path_id: usize) {
    if let Some(bucket) = self.bucket_li.get_mut(path_id) {
      bucket.clear();
    }
  }

  pub fn drain_all(&mut self) {
    for bucket in &mut self.bucket_li {
      bucket.clear();
    }
  }

  #[must_use]
  pub fn is_idle(&self) -> bool {
    self.busy_li.iter().all(|busy| !*busy) && self.bucket_li.iter().all(VecDeque::is_empty)
  }
}

/// Session I/O bridge shared by `driver` (`HioMpConn`) and `mux` (`HioMpMux`).
pub(crate) struct SessionIo {
  pub session: MpSession,
  pub pending_send: VecDeque<(u32, Bytes, bool)>,
  pub pending_chunk: Option<Chunk>,
  pub chunk_tx: ChunkTx,
  pub dgram_tx: DgramTx,
  pub cmd_rx: Option<CmdRx>,
  pub disconnected_deadline: Option<Instant>,
  pub close_cmd_deadline: Option<Instant>,
  pub tx_close_deadline: Option<Instant>,
  pub last_pub: Instant,
  pub last_pub_state: u8,
  pub last_pub_busy: bool,
  pub view: Rc<ConnView>,
}

impl SessionIo {
  #[must_use]
  pub fn new(
    session: MpSession,
    chunk_tx: ChunkTx,
    dgram_tx: DgramTx,
    cmd_rx: CmdRx,
    view: Rc<ConnView>,
    now: Instant,
  ) -> Self {
    let last_pub_busy = view.publish(&session);
    Self {
      session,
      pending_send: VecDeque::new(),
      pending_chunk: None,
      chunk_tx,
      dgram_tx,
      cmd_rx: Some(cmd_rx),
      disconnected_deadline: None,
      close_cmd_deadline: None,
      tx_close_deadline: None,
      last_pub: now,
      last_pub_state: 0,
      last_pub_busy,
      view,
    }
  }

  fn enqueue_send(&mut self, stream: u32, data: Bytes, fin: bool) -> StdResult<(), (Error, Bytes)> {
    self.session.queue_send_or_return(stream, data)?;
    if fin && let Err(err) = self.session.finish_stream(stream) {
      log::warn!("stream {stream} finish dropped: {err:?}");
    }
    Ok(())
  }

  /// Drains pending backpressured sends first, then worker commands.
  pub fn apply_cmd_li(&mut self, now: Instant, disconnect_drain: Duration, close_flush: Duration) {
    let mut pending = mem::take(&mut self.pending_send);
    while let Some((stream, data, fin)) = pending.pop_front() {
      match self.enqueue_send(stream, data, fin) {
        Err((Error::WindowFull, returned)) => {
          pending.push_front((stream, returned, fin));
          self.pending_send = pending;
          return;
        }
        Err((err, _)) => log::warn!("stream {stream} send dropped: {err:?}"),
        Ok(()) => {}
      }
    }
    if self.disconnected_deadline.is_some() {
      return;
    }
    let Some(cmd_rx) = self.cmd_rx.take() else {
      return;
    };
    loop {
      match cmd_rx.try_recv() {
        Ok(ShardCmd::Send { stream, data, fin }) => match self.enqueue_send(stream, data, fin) {
          Err((Error::WindowFull, returned)) => {
            self.pending_send.push_back((stream, returned, fin));
            break;
          }
          Err((err, _)) => log::warn!("stream {stream} send dropped: {err:?}"),
          Ok(()) => {}
        },
        Ok(ShardCmd::SendDgram(data)) => {
          let _ = self.session.queue_datagram(data);
        }
        Ok(ShardCmd::SetClass { stream, class }) => {
          let _ = self.session.set_stream_class(stream, class);
        }
        Ok(ShardCmd::SwitchCc(mode)) => {
          self.session.set_congestion_mode(mode, now);
        }
        Ok(ShardCmd::Open {
          class,
          ordered,
          reply,
        }) => {
          let id = self.session.open_stream(class, ordered);
          let _ = reply.send(id);
        }
        Ok(ShardCmd::Close) => {
          self.close_cmd_deadline.get_or_insert(now + close_flush);
        }
        Err(TryRecvErr::Empty) => break,
        Err(TryRecvErr::Closed) => {
          self
            .disconnected_deadline
            .get_or_insert(now + disconnect_drain);
          break;
        }
      }
    }
    self.cmd_rx = Some(cmd_rx);
  }

  /// Forwards delivered unreliable datagrams without blocking the driver.
  pub fn deliver_dgram_li(&mut self) {
    while let Some(dgram) = self.session.poll_datagram() {
      if self.dgram_tx.try_send(dgram).is_err() {
        return;
      }
    }
  }

  /// Hands delivered chunks to the bounded shard channel without dropping on backpressure.
  pub fn deliver_chunk_li(&mut self) {
    loop {
      let item = if let Some(c) = self.pending_chunk.take() {
        c
      } else {
        let Some(c) = self.session.poll_chunk() else {
          return;
        };
        c
      };
      if let Err(err) = self.chunk_tx.try_send(item) {
        if let TrySendErr::Full(returned) = err {
          self.pending_chunk = Some(returned);
        }
        return;
      }
    }
  }

  /// Delivers one borrowed datagram (or split GRO segment) into `session` with ECN bits.
  pub fn deliver_plain(
    &mut self,
    path_id: usize,
    slice: &[u8],
    ecn: u8,
    rx_arena: &mut BytesMut,
    now: Instant,
  ) {
    let ecn_bits = ecn & 0x03;
    if slice.len() >= 2
      && (slice[1] == PacketKind::Data.to_u8() || slice[1] == PacketKind::Datagram.to_u8())
    {
      if rx_arena.capacity().saturating_sub(rx_arena.len()) < slice.len() {
        *rx_arena = BytesMut::with_capacity(RX_ARENA_CAP.max(slice.len()));
      }
      let len = slice.len();
      rx_arena.extend_from_slice(slice);
      let frozen = rx_arena.split_to(len).freeze();
      let _ = self
        .session
        .on_datagram_bytes_ecn(path_id, frozen, ecn_bits, now);
    } else {
      let _ = self.session.on_datagram_ecn(path_id, slice, ecn_bits, now);
    }
  }

  /// Delivers an owned zero-copy datagram buffer into `session` with ECN bits.
  pub fn deliver_plain_bytes(&mut self, path_id: usize, raw: Bytes, ecn: u8, now: Instant) {
    let _ = self
      .session
      .on_datagram_bytes_ecn(path_id, raw, ecn & 0x03, now);
  }

  /// Transitions `session` to closed once queued stream writes drain or a grace deadline expires.
  pub fn maybe_close(&mut self, now: Instant) {
    if self.session.is_closed() {
      return;
    }
    let pending_empty = self.pending_send.is_empty();
    let ready = self
      .close_cmd_deadline
      .is_some_and(|dl| close_due(&self.session, pending_empty, now, dl))
      || self
        .disconnected_deadline
        .is_some_and(|dl| close_due(&self.session, pending_empty, now, dl));
    if ready {
      self.session.close(CloseReason::Normal, now);
    }
  }

  /// Publishes `ConnView` snapshots on state changes, idle transitions, or `pub_interval`.
  pub fn publish_view(&mut self, now: Instant, pub_interval: Duration) {
    let state_tag = match self.session.state() {
      SessionState::Handshaking => 0u8,
      SessionState::Active => 1u8,
      SessionState::Closed(_) => 2u8,
    };
    let drained_to_idle =
      self.last_pub_busy && tx_drained(&self.session, self.pending_send.is_empty());
    if state_tag != self.last_pub_state
      || drained_to_idle
      || now.saturating_duration_since(self.last_pub) >= pub_interval
    {
      self.last_pub_state = state_tag;
      self.last_pub = now;
      self.last_pub_busy = self.view.publish(&self.session);
    }
  }

  /// Returns `true` when the closed session has drained all TX tasks or its drain deadline expired.
  pub fn close_drain_done(&mut self, now: Instant, tx_idle: bool, drain_max: Duration) -> bool {
    let session_closed = self.session.is_closed() && !self.session.close_pending();
    if !session_closed {
      self.tx_close_deadline = None;
      return false;
    }
    if tx_idle {
      return true;
    }
    let limit = *self.tx_close_deadline.get_or_insert(now + drain_max);
    now >= limit
  }

  /// Computes the next session or teardown deadline.
  pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
    let mut dl = self.session.next_timer(now);
    if !self.session.is_closed() {
      for d in [self.disconnected_deadline, self.close_cmd_deadline]
        .into_iter()
        .flatten()
      {
        dl = Some(dl.map_or(d, |cur| cur.min(d)));
      }
    }
    if let Some(close_dl) = self.tx_close_deadline {
      dl = Some(dl.map_or(close_dl, |cur| cur.min(close_dl)));
    }
    dl
  }

  pub fn drain_and_drop_cmd(&mut self) {
    if let Some(rx) = self.cmd_rx.take() {
      while rx.try_recv().is_ok() {}
      drop(rx);
    }
  }
}
