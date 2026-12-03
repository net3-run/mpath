//! Daemon-side non-interactive exec session loop with bounded backpressure.

use std::{
  collections::VecDeque,
  future::pending,
  rc::Rc,
  time::{Duration, Instant},
};

use bytes::Bytes;
use hio::{Either, select, sync::AbortToken, time::timeout};
use mpath_core::{Error as MpError, StreamClass};
use mpath_hio::MuxSessionHandle;

use super::{
  DaemonState, EXEC_KEEPALIVE, HANDSHAKE_WAIT_MAX, IDLE_FALLBACK_TICK, MAX_TX_QUEUE_BYTE,
  SERVER_KEEPALIVE,
};
use crate::{
  exec::{ExecEvent, ExecSession, MAX_STDIN_QUEUE_BYTE},
  proto::{ExecFrameDecoder, ExecStreamFrame},
};

const BACKPRESSURE_RETRY: Duration = Duration::from_millis(5);

async fn drain_exec_peer_close(handle: &MuxSessionHandle, max_wait: Duration) {
  let deadline = Instant::now() + max_wait;
  loop {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      break;
    }
    match timeout(rem, handle.recv()).await {
      Ok(Some(_)) => {}
      Ok(None) | Err(_) => break,
    }
  }
}

enum DrainTx {
  Ok,
  SentFin,
  Full,
  Closed,
}

fn try_drain_tx_queue(
  handle: &MuxSessionHandle,
  sid: u32,
  tx_queue: &mut VecDeque<(Bytes, bool)>,
  queued_byte_cnt: &mut usize,
) -> DrainTx {
  while let Some((payload, fin)) = tx_queue.pop_front() {
    let len = payload.len();
    match handle.handle().try_send(sid, payload.clone(), fin) {
      Ok(()) => {
        *queued_byte_cnt = queued_byte_cnt.saturating_sub(len);
        if fin {
          return DrainTx::SentFin;
        }
      }
      Err(MpError::WindowFull) => {
        tx_queue.push_front((payload, fin));
        return DrainTx::Full;
      }
      Err(_) => {
        *queued_byte_cnt = queued_byte_cnt.saturating_sub(len);
        return DrainTx::Closed;
      }
    }
  }
  DrainTx::Ok
}

pub(super) async fn run_exec_session(
  state: Rc<DaemonState>,
  handle: MuxSessionHandle,
  mut exec: ExecSession,
  idle_timeout_sec: u64,
  session_stop: AbortToken,
) {
  let started_at = Instant::now();
  let mut last_contact = started_at;
  let mut last_ka = started_at;
  let mut out_stream: Option<u32> = None;
  let mut tx_queue: VecDeque<(Bytes, bool)> = VecDeque::new();
  let mut queued_byte_cnt = 0usize;
  let mut rx_decoder = ExecFrameDecoder::default();
  let mut exit_code_opt: Option<i32> = None;
  let mut exec_done = false;

  loop {
    if state.stop.is_aborted() || session_stop.is_aborted() {
      exec.terminate();
      break;
    }

    if out_stream.is_none()
      && handle.is_established()
      && let Ok(sid) = handle.open_stream(StreamClass::Highspeed, true).await
    {
      out_stream = Some(sid);
    }

    let mut tx_full = false;
    if let Some(sid) = out_stream {
      match try_drain_tx_queue(&handle, sid, &mut tx_queue, &mut queued_byte_cnt) {
        DrainTx::Ok => {
          if exit_code_opt.is_some() {
            drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
            break;
          }
        }
        DrainTx::SentFin => {
          drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
          break;
        }
        DrainTx::Full => tx_full = true,
        DrainTx::Closed => break,
      }
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    // A command that produces no output still needs outbound packets: the peer measures
    // connection liveness from inbound traffic alone.
    if handle.is_established() && now.saturating_duration_since(last_ka) >= SERVER_KEEPALIVE {
      last_ka = now;
      let _ = handle.try_send_datagram(Bytes::from_static(EXEC_KEEPALIVE));
    }
    let silence = now.saturating_duration_since(last_contact);
    if idle_timeout_sec > 0 && silence >= Duration::from_secs(idle_timeout_sec) {
      exec.terminate();
      break;
    }

    if exec_done
      && out_stream.is_none()
      && now.saturating_duration_since(started_at) >= HANDSHAKE_WAIT_MAX
    {
      break;
    }

    // Backlog near the cap means the child is not reading: poll quickly until the pipe drains.
    let stdin_full = exec.stdin_backlog_byte() >= MAX_STDIN_QUEUE_BYTE / 2;

    let wait_dur = if tx_full || stdin_full {
      BACKPRESSURE_RETRY
    } else if exec_done && out_stream.is_none() {
      HANDSHAKE_WAIT_MAX
        .saturating_sub(now.saturating_duration_since(started_at))
        .max(Duration::from_millis(1))
    } else if idle_timeout_sec > 0 {
      Duration::from_secs(idle_timeout_sec)
        .saturating_sub(silence)
        .max(Duration::from_millis(1))
    } else {
      IDLE_FALLBACK_TICK
    };

    // When `tx_queue` hits the 4 MiB cap, pause `exec.recv()` so the child pipe fd stops
    // draining and kernel backpressure throttles the child instead of dropping output or OOMing.
    let paused = queued_byte_cnt >= MAX_TX_QUEUE_BYTE;
    let exec_fut = async {
      if exec_done || paused {
        pending().await
      } else {
        exec.recv().await
      }
    };
    let est_fut = async {
      if out_stream.is_some() {
        pending().await
      } else {
        let est_rem = HANDSHAKE_WAIT_MAX
          .saturating_sub(now.saturating_duration_since(started_at))
          .max(Duration::from_millis(1));
        handle.wait_established(est_rem).await
      }
    };
    let stream_fut = async {
      // Pause stream reads near the cap so the mux window backpressures the client instead of
      // `write_stdin` having to reject (and drop) further frames.
      if stdin_full {
        pending().await
      } else {
        handle.recv().await
      }
    };
    let net_fut = select(stream_fut, handle.recv_datagram());
    let io_fut = select(select(exec_fut, est_fut), net_fut);

    let net_evt = match timeout(wait_dur, select(state.wait_stop(&session_stop), io_fut)).await {
      Ok(Either::Left(())) => {
        exec.terminate();
        break;
      }
      Ok(Either::Right(Either::Left(Either::Left(Some(ExecEvent::Stdout(b)))))) => {
        let payload = ExecStreamFrame::Stdout(b).encode_bytes();
        queued_byte_cnt = queued_byte_cnt.saturating_add(payload.len());
        tx_queue.push_back((payload, false));
        None
      }
      Ok(Either::Right(Either::Left(Either::Left(Some(ExecEvent::Stderr(b)))))) => {
        let payload = ExecStreamFrame::Stderr(b).encode_bytes();
        queued_byte_cnt = queued_byte_cnt.saturating_add(payload.len());
        tx_queue.push_back((payload, false));
        None
      }
      Ok(Either::Right(Either::Left(Either::Left(Some(ExecEvent::Exit(code)))))) => {
        exit_code_opt = Some(code);
        exec_done = true;
        let payload = ExecStreamFrame::Exit(code).encode_bytes();
        queued_byte_cnt = queued_byte_cnt.saturating_add(payload.len());
        tx_queue.push_back((payload, true));
        None
      }
      Ok(Either::Right(Either::Left(Either::Left(None)))) => {
        exec_done = true;
        if exit_code_opt.is_none() {
          exit_code_opt = Some(1);
          let payload = ExecStreamFrame::Exit(1).encode_bytes();
          queued_byte_cnt = queued_byte_cnt.saturating_add(payload.len());
          tx_queue.push_back((payload, true));
        }
        None
      }
      Ok(Either::Right(Either::Left(Either::Right(Ok(_))))) => None,
      Ok(Either::Right(Either::Left(Either::Right(Err(_))))) => break,
      Ok(Either::Right(Either::Right(ev))) => Some(ev),
      Err(_) => None,
    };

    match net_evt {
      Some(Either::Left(Some(chunk))) => {
        last_contact = Instant::now();
        rx_decoder.push(&chunk.data);
        while let Ok(Some(frame)) = rx_decoder.next_frame() {
          match frame {
            ExecStreamFrame::Stdin(b) => {
              if let Err(err) = exec.write_stdin(&b) {
                log::warn!("bbb exec stdin rejected: {err}");
              }
            }
            ExecStreamFrame::StdinEof => exec.close_stdin(),
            _ => {}
          }
        }
      }
      Some(Either::Left(None)) => break,
      Some(Either::Right(Some(_hb))) => {
        last_contact = Instant::now();
        // Answer every client heartbeat so the peer's inbound clock keeps advancing.
        let _ = handle.try_send_datagram(Bytes::from_static(EXEC_KEEPALIVE));
        last_ka = Instant::now();
      }
      Some(Either::Right(None)) => break,
      None => {}
    }
  }
  if !exec_done {
    exec.terminate();
  }
  let _ = handle.close().await;
}
