use std::sync::{
  Arc,
  atomic::{AtomicU64, Ordering},
};

use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_core::{Chunk, Error, Result, StreamClass, wire::CloseReason};
use qio::chan::{AsyncRx, MAsyncTx, MTx, OneshotTx, Rx, mpsc, oneshot};

/// Cross-core command for the `qio` reactor thread.
pub(crate) enum ShardCmd {
  /// Queue one message on a stream.
  Send { stream: u32, data: Bytes, fin: bool },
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
/// Driver wakeup signal: RX tasks and shard senders `try_send(())`, the driver awaits the rx.
pub(crate) type SigTx = MTx<mpsc::Ring<()>>;
pub(crate) type SigRx = AsyncRx<mpsc::Ring<()>>;

/// Handle handed to CPU-pinned worker threads: sends `Bytes` chunks and
/// lane-switch commands by value with hard backpressure, receives delivered
/// chunks; both ends are bounded so memory stays capped.
pub struct MpShardHandle {
  cmd_tx: CmdTx,
  chunk_rx: ChunkRx,
  sig_tx: SigTx,
  wire_rate_bps: Arc<AtomicU64>,
}

const SHARD_CMD_CAP: usize = 128;
const SHARD_CHUNK_CAP: usize = 256;

pub(crate) fn shard_pair_full() -> (CmdTx, CmdRx, ChunkTx, ChunkRx, SigTx, SigRx) {
  let (cmd_tx, cmd_rx) = mpsc::bounded_async_block(SHARD_CMD_CAP);
  let (chunk_tx, chunk_rx) = mpsc::bounded_block_async(SHARD_CHUNK_CAP);
  let (sig_tx, sig_rx) = mpsc::bounded_block_async(1);
  (cmd_tx, cmd_rx, chunk_tx, chunk_rx, sig_tx, sig_rx)
}

impl MpShardHandle {
  /// Assembles the handle from reactor-side channel ends.
  #[must_use]
  pub(crate) fn from_parts(
    cmd_tx: CmdTx,
    chunk_rx: ChunkRx,
    sig_tx: SigTx,
    wire_rate_bps: Arc<AtomicU64>,
  ) -> Self {
    Self {
      cmd_tx,
      chunk_rx,
      sig_tx,
      wire_rate_bps,
    }
  }

  /// Latest driver-published aggregate wire throughput estimate (bytes/s).
  #[must_use]
  pub fn wire_rate_bps(&self) -> u64 {
    self.wire_rate_bps.load(Ordering::Relaxed)
  }

  fn wake(&self) {
    let _ = self.sig_tx.try_send(());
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
    self.chunk_rx.recv().await.ok()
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
    self.chunk_rx.try_recv().ok()
  }
}
