use std::{cell::RefCell, time::Duration};

use bytes::Bytes;
use hio::{
  chan::{
    AsyncRx, CloseHandle, MAsyncRx, MAsyncTx, MTx, OneshotTx, Rx, TrySendErr, mpmc, mpsc, oneshot,
  },
  time::timeout,
};
use mpath_cc::CongestionMode;
use mpath_core::{Chunk, Error, Result, StreamClass, wire::CloseReason};

/// Cross-core command for the `hio` reactor thread.
pub(crate) enum ShardCmd {
  /// Queue one message on a stream.
  Send { stream: u32, data: Bytes, fin: bool },
  /// Queue one unreliable low-latency datagram.
  SendDgram(Bytes),
  /// Hot-switch a stream's congestion lane.
  SetClass { stream: u32, class: StreamClass },
  /// Switch the congestion engine family.
  SwitchCc(CongestionMode),
  /// Open a stream; the assigned id is echoed back through `reply`.
  Open {
    class: StreamClass,
    ordered: bool,
    reply: OneshotTx<u32>,
  },
  /// Graceful shutdown with flush barrier.
  Close,
}

pub(crate) type CmdTx = MAsyncTx<mpsc::Ring<ShardCmd>>;
pub(crate) type CmdRx = Rx<mpsc::Ring<ShardCmd>>;
pub(crate) type ChunkTx = MTx<mpsc::Ring<Chunk>>;
pub(crate) type ChunkRx = AsyncRx<mpsc::Ring<Chunk>>;
pub(crate) type DgramTx = MTx<mpsc::Ring<Bytes>>;
pub(crate) type DgramRx = AsyncRx<mpsc::Ring<Bytes>>;
/// Driver wakeup signal from cross-core shard callers carrying a session/slot tag.
pub(crate) type SigTx = MTx<mpsc::Ring<u64>>;
pub(crate) type SigRx = AsyncRx<mpsc::Ring<u64>>;
pub(crate) type CloseTx = CloseHandle<mpmc::Null>;
pub(crate) type CloseRx = MAsyncRx<mpmc::Null>;

fn map_try_send_err<T>(err: TrySendErr<T>) -> Error {
  match err {
    TrySendErr::Full(_) => Error::WindowFull,
    TrySendErr::Closed(_) => Error::Closed(CloseReason::Normal),
  }
}

/// Temporarily owns a receiver taken out of its slot and restores it on drop.
///
/// Taking the receiver without a `RefCell` borrow lets a cancelled `recv`
/// future put the receiver back, so `select` cancellation never loses it.
struct SlotGuard<'a, T> {
  slot: &'a RefCell<Option<T>>,
  val: Option<T>,
}

impl<'a, T> SlotGuard<'a, T> {
  fn take(slot: &'a RefCell<Option<T>>) -> Option<Self> {
    Some(Self {
      slot,
      val: Some(slot.borrow_mut().take()?),
    })
  }

  fn get_mut(&mut self) -> &mut T {
    self.val.as_mut().expect("slot guard owns the receiver")
  }
}

impl<T> Drop for SlotGuard<'_, T> {
  fn drop(&mut self) {
    if let Some(val) = self.val.take() {
      *self.slot.borrow_mut() = Some(val);
    }
  }
}

/// Handle handed to worker tasks: sends `Bytes` chunks, unreliable datagrams,
/// and lane-switch commands by value with hard backpressure and receives delivered data.
pub struct MpShardHandle {
  cmd_tx: Option<CmdTx>,
  chunk_rx: RefCell<Option<ChunkRx>>,
  dgram_rx: RefCell<Option<DgramRx>>,
  sig_tx: SigTx,
  sig_tag: u64,
  close_rx: CloseRx,
}

const SHARD_CMD_CAP: usize = 256;
const SHARD_CHUNK_CAP: usize = 2048;
const SHARD_DGRAM_CAP: usize = 256;
/// Last-resort bound on waiting for reactor teardown after `Close`; the reactor
/// normally drops `close_tx` as soon as its bounded drain completes.
const CLOSE_ACK_TIMEOUT_MAX: Duration = Duration::from_secs(8);
const CLOSE_ENQUEUE_MAX: Duration = Duration::from_secs(2);
/// Refill watermark that wakes the driver after the application drains half.
const SHARD_CHUNK_WAKE_LOW: usize = SHARD_CHUNK_CAP / 2;

pub(crate) fn shard_data_chan_li() -> (CmdTx, CmdRx, ChunkTx, ChunkRx, DgramTx, DgramRx) {
  let (cmd_tx, cmd_rx) = mpsc::bounded_async_block(SHARD_CMD_CAP);
  let (chunk_tx, chunk_rx) = mpsc::bounded_block_async(SHARD_CHUNK_CAP);
  let (dgram_tx, dgram_rx) = mpsc::bounded_block_async(SHARD_DGRAM_CAP);
  (cmd_tx, cmd_rx, chunk_tx, chunk_rx, dgram_tx, dgram_rx)
}

pub(crate) fn sig_chan(cap: usize) -> (SigTx, SigRx) {
  mpsc::bounded_block_async(cap.max(1))
}

pub(crate) fn close_chan() -> (CloseTx, CloseRx) {
  mpmc::null_async()
}

impl MpShardHandle {
  /// Assembles the handle from reactor-side channel ends.
  #[must_use]
  pub(crate) fn from_parts(
    cmd_tx: CmdTx,
    chunk_rx: ChunkRx,
    dgram_rx: DgramRx,
    sig_tx: SigTx,
    sig_tag: u64,
    close_rx: CloseRx,
  ) -> Self {
    Self {
      cmd_tx: Some(cmd_tx),
      chunk_rx: RefCell::new(Some(chunk_rx)),
      dgram_rx: RefCell::new(Some(dgram_rx)),
      sig_tx,
      sig_tag,
      close_rx,
    }
  }

  fn wake(&self) {
    let _ = self.sig_tx.try_send(self.sig_tag);
  }

  fn cmd_tx(&self) -> Result<&CmdTx> {
    self
      .cmd_tx
      .as_ref()
      .ok_or(Error::Closed(CloseReason::Normal))
  }

  /// Wakes the driver once the application has drained enough chunks to let a
  /// backpressured `pending_chunk` make progress immediately.
  fn maybe_wake_rx(&self) {
    let len = self.chunk_rx.borrow().as_ref().map_or(0, |rx| rx.len());
    if len == SHARD_CHUNK_CAP - 1 || len == SHARD_CHUNK_WAKE_LOW || len == 0 {
      self.wake();
    }
  }

  /// Queues one message; blocks the worker until the reactor has capacity.
  pub async fn send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    self
      .cmd_tx()?
      .send(ShardCmd::Send { stream, data, fin })
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Receives one delivered chunk; `None` once the session closed.
  pub async fn recv(&self) -> Option<Chunk> {
    let chunk = {
      let mut guard = SlotGuard::take(&self.chunk_rx)?;
      guard.get_mut().recv().await.ok()
    };
    if chunk.is_some() {
      self.maybe_wake_rx();
    }
    chunk
  }

  /// Hot-switches the stream's lane on the live session.
  pub async fn set_stream_class(&self, stream: u32, class: StreamClass) -> Result<()> {
    self
      .cmd_tx()?
      .send(ShardCmd::SetClass { stream, class })
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Switches the congestion engine family.
  pub async fn switch_cc(&self, mode: CongestionMode) -> Result<()> {
    self
      .cmd_tx()?
      .send(ShardCmd::SwitchCc(mode))
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Opens a stream and waits for the assigned id.
  pub async fn open_stream(&self, class: StreamClass, ordered: bool) -> Result<u32> {
    let (reply, rx) = oneshot::channel();
    self
      .cmd_tx()?
      .send(ShardCmd::Open {
        class,
        ordered,
        reply,
      })
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    rx.await.map_err(|_| Error::Closed(CloseReason::Normal))
  }

  /// Closes the session gracefully and waits for Close frames and socket teardown.
  pub async fn close(&self) -> Result<()> {
    if let Some(tx) = self.cmd_tx.as_ref() {
      let _ = timeout(CLOSE_ENQUEUE_MAX, tx.send(ShardCmd::Close)).await;
      self.wake();
    }
    // Guard against external `AsyncLink` implementations whose receive future
    // cannot be cancelled, which would otherwise wedge `close()` forever.
    let _ = timeout(CLOSE_ACK_TIMEOUT_MAX, self.close_rx.recv()).await;
    Ok(())
  }

  /// Non-blocking send for workers that poll instead of awaiting.
  pub fn try_send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    self
      .cmd_tx()?
      .try_send(ShardCmd::Send { stream, data, fin })
      .map_err(map_try_send_err)?;
    self.wake();
    Ok(())
  }

  /// Non-blocking receive.
  pub fn try_recv(&self) -> Option<Chunk> {
    let chunk = self
      .chunk_rx
      .borrow()
      .as_ref()
      .and_then(|rx| rx.try_recv().ok());
    if chunk.is_some() {
      self.maybe_wake_rx();
    }
    chunk
  }

  /// Queues one unreliable low-latency datagram; drops oldest in session core if full.
  pub async fn send_datagram(&self, data: Bytes) -> Result<()> {
    self
      .cmd_tx()?
      .send(ShardCmd::SendDgram(data))
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Non-blocking unreliable datagram send.
  pub fn try_send_datagram(&self, data: Bytes) -> Result<()> {
    self
      .cmd_tx()?
      .try_send(ShardCmd::SendDgram(data))
      .map_err(map_try_send_err)?;
    self.wake();
    Ok(())
  }

  /// Receives one delivered unreliable datagram; `None` once the session closed.
  pub async fn recv_datagram(&self) -> Option<Bytes> {
    let mut guard = SlotGuard::take(&self.dgram_rx)?;
    guard.get_mut().recv().await.ok()
  }

  /// Non-blocking unreliable datagram receive.
  pub fn try_recv_datagram(&self) -> Option<Bytes> {
    self
      .dgram_rx
      .borrow()
      .as_ref()
      .and_then(|rx| rx.try_recv().ok())
  }
}

impl Drop for MpShardHandle {
  fn drop(&mut self) {
    // Drop `cmd_tx` before waking so the reactor immediately observes `TryRecvErr::Closed`.
    self.cmd_tx = None;
    self.wake();
  }
}
