use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_core::{Chunk, Error, Result, StreamClass, wire::CloseReason};
use qio::chan::{AsyncRx, MAsyncTx, MTx, OneshotTx, Rx, mpsc, oneshot};

/// Cross-core command for the `qio` reactor thread.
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
  /// Graceful shutdown with flush barrier acknowledgement.
  Close { reply: OneshotTx<()> },
}

pub(crate) type CmdTx = MAsyncTx<mpsc::Ring<ShardCmd>>;
pub(crate) type CmdRx = Rx<mpsc::Ring<ShardCmd>>;
pub(crate) type ChunkTx = MTx<mpsc::Ring<Chunk>>;
pub(crate) type ChunkRx = AsyncRx<mpsc::Ring<Chunk>>;
pub(crate) type DgramTx = MTx<mpsc::Ring<Bytes>>;
pub(crate) type DgramRx = AsyncRx<mpsc::Ring<Bytes>>;
/// Driver wakeup signal from cross-core shard callers.
pub(crate) type SigTx = MTx<mpsc::Ring<()>>;
pub(crate) type SigRx = AsyncRx<mpsc::Ring<()>>;

/// Handle handed to worker tasks: sends `Bytes` chunks, unreliable datagrams,
/// and lane-switch commands by value with hard backpressure and receives delivered data.
pub struct MpShardHandle {
  cmd_tx: CmdTx,
  chunk_rx: ChunkRx,
  dgram_rx: DgramRx,
  sig_tx: SigTx,
}

const SHARD_CMD_CAP: usize = 256;
const SHARD_CHUNK_CAP: usize = 2048;
const SHARD_DGRAM_CAP: usize = 256;
/// Refill watermark that wakes the driver after the application drains half.
const SHARD_CHUNK_WAKE_LOW: usize = SHARD_CHUNK_CAP / 2;

pub(crate) fn shard_pair_full() -> (
  CmdTx,
  CmdRx,
  ChunkTx,
  ChunkRx,
  DgramTx,
  DgramRx,
  SigTx,
  SigRx,
) {
  let (cmd_tx, cmd_rx) = mpsc::bounded_async_block(SHARD_CMD_CAP);
  let (chunk_tx, chunk_rx) = mpsc::bounded_block_async(SHARD_CHUNK_CAP);
  let (dgram_tx, dgram_rx) = mpsc::bounded_block_async(SHARD_DGRAM_CAP);
  let (sig_tx, sig_rx) = mpsc::bounded_block_async(1);
  (
    cmd_tx, cmd_rx, chunk_tx, chunk_rx, dgram_tx, dgram_rx, sig_tx, sig_rx,
  )
}

impl MpShardHandle {
  /// Assembles the handle from reactor-side channel ends.
  #[must_use]
  pub(crate) fn from_parts(
    cmd_tx: CmdTx,
    chunk_rx: ChunkRx,
    dgram_rx: DgramRx,
    sig_tx: SigTx,
  ) -> Self {
    Self {
      cmd_tx,
      chunk_rx,
      dgram_rx,
      sig_tx,
    }
  }

  fn wake(&self) {
    let _ = self.sig_tx.try_send(());
  }

  /// Wakes the driver once the application has drained enough chunks to let a
  /// backpressured `pending_chunk` make progress, so delivery never waits for
  /// the 50 ms driver tick.
  fn maybe_wake_rx(&self) {
    let len = self.chunk_rx.len();
    if len == SHARD_CHUNK_CAP - 1 || len == SHARD_CHUNK_WAKE_LOW || len == 0 {
      self.wake();
    }
  }

  /// Queues one message; blocks the worker until the reactor has capacity.
  pub async fn send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    self
      .cmd_tx
      .send(ShardCmd::Send { stream, data, fin })
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Receives one delivered chunk; `None` once the session closed.
  pub async fn recv(&self) -> Option<Chunk> {
    let chunk = self.chunk_rx.recv().await.ok();
    if chunk.is_some() {
      self.maybe_wake_rx();
    }
    chunk
  }

  /// Hot-switches the stream's lane on the live session.
  pub async fn set_stream_class(&self, stream: u32, class: StreamClass) -> Result<()> {
    self
      .cmd_tx
      .send(ShardCmd::SetClass { stream, class })
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Switches the congestion engine family.
  pub async fn switch_cc(&self, mode: CongestionMode) -> Result<()> {
    self
      .cmd_tx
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
      .cmd_tx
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

  /// Closes the session gracefully and waits for Close frames to flush.
  pub async fn close(&self) -> Result<()> {
    let (reply, rx) = oneshot::channel();
    self
      .cmd_tx
      .send(ShardCmd::Close { reply })
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    let _ = rx.await;
    Ok(())
  }

  /// Non-blocking send for workers that poll instead of awaiting.
  pub fn try_send(&self, stream: u32, data: Bytes, fin: bool) -> Result<()> {
    self
      .cmd_tx
      .try_send(ShardCmd::Send { stream, data, fin })
      .map_err(|_| Error::WindowFull)?;
    self.wake();
    Ok(())
  }

  /// Non-blocking receive.
  pub fn try_recv(&self) -> Option<Chunk> {
    let chunk = self.chunk_rx.try_recv().ok();
    if chunk.is_some() {
      self.maybe_wake_rx();
    }
    chunk
  }

  /// Queues one unreliable low-latency datagram; drops oldest in session core if full.
  pub async fn send_datagram(&self, data: Bytes) -> Result<()> {
    self
      .cmd_tx
      .send(ShardCmd::SendDgram(data))
      .await
      .map_err(|_| Error::Closed(CloseReason::Normal))?;
    self.wake();
    Ok(())
  }

  /// Non-blocking unreliable datagram send.
  pub fn try_send_datagram(&self, data: Bytes) -> Result<()> {
    self
      .cmd_tx
      .try_send(ShardCmd::SendDgram(data))
      .map_err(|_| Error::WindowFull)?;
    self.wake();
    Ok(())
  }

  /// Receives one delivered unreliable datagram; `None` once the session closed.
  pub async fn recv_datagram(&self) -> Option<Bytes> {
    self.dgram_rx.recv().await.ok()
  }

  /// Non-blocking unreliable datagram receive.
  pub fn try_recv_datagram(&self) -> Option<Bytes> {
    self.dgram_rx.try_recv().ok()
  }
}
