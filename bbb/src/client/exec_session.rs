//! Non-interactive exec client loop: stdin streaming, output frames and precise wakeups.

use std::{
  future::pending,
  io::{self, Write},
  result::Result as StdResult,
  time::{Duration, Instant},
};

use bytes::Bytes;
use hio::{Either, chan::mpsc, select, spawn_local, time::timeout};
use mpath_core::{Chunk, StreamClass};

use super::{ClientConn, SessionIo, roam::RoamTracker, spawn_stdin_reader};
use crate::{
  Result,
  proto::{ExecFrameDecoder, ExecStreamFrame},
  status::ClientPub,
  tty::{ClientSignal, watch_client_signal},
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(3);
const PENDING_HEARTBEAT: &[u8] = b"HB";

type ExecNetEvt<E> = Either<Option<Chunk>, Either<Option<Bytes>, StdResult<(u64, u8), E>>>;

/// Next action after one network event.
enum NetStep {
  Continue,
  Break,
  Exit(i32),
}

pub(super) async fn run_exec_client(conn: ClientConn, io: SessionIo) -> Result<i32> {
  let SessionIo {
    key,
    srv_udp_li,
    tcp_sa_li,
    stat_ctx,
    reconnect,
  } = io;
  let in_stream = conn.open_stream(StreamClass::Highspeed, true).await?;
  let (mut stdin_rx, stdin_task) = spawn_stdin_reader()?;
  let (sig_tx, mut sig_rx) = mpsc::bounded_async(8);
  let sig_task = spawn_local(watch_client_signal(sig_tx, false));
  let (roam_done_tx, mut roam_done_rx) = mpsc::bounded_async(8);

  let mut stdout = io::stdout();
  let mut stderr = io::stderr();
  let mut decoder = ExecFrameDecoder::default();
  let mut last_hb = Instant::now();
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa_li, reconnect);
  let mut stat_pub = ClientPub::new(stat_ctx);
  let mut stdin_done = false;
  let mut exit_code = 0i32;

  loop {
    let now = Instant::now();
    roam.sync_recv(conn.last_recv_at());
    stat_pub.tick(
      &conn,
      super::session_phase(&conn, &roam),
      roam.attempt_cnt_u16(),
      roam.retry_sec(),
    );
    if now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL {
      last_hb = now;
      if conn
        .try_send_datagram(Bytes::from_static(PENDING_HEARTBEAT))
        .is_ok()
      {
        roam.on_outbound(now, conn.srtt());
      }
    }
    let silence = now.saturating_duration_since(conn.last_recv_at());
    let _ = roam.status_banner(silence, now);
    if roam.due(now) {
      roam.start_recovery(conn.path_adder(), roam_done_tx.clone());
    }

    // A healthy idle exec session only wakes for its heartbeat or roaming deadline.
    let mut next = last_hb + HEARTBEAT_INTERVAL;
    if let Some(at) = roam.next_deadline(now, conn.last_recv_at()) {
      next = next.min(at);
    }
    let wait_dur = next
      .saturating_duration_since(now)
      .clamp(Duration::from_millis(1), HEARTBEAT_INTERVAL);

    let net_or_roam = select(
      conn.recv(),
      select(conn.recv_datagram(), roam_done_rx.recv()),
    );
    let stdin_fut = async {
      if stdin_done {
        pending().await
      } else {
        stdin_rx.recv().await
      }
    };
    let in_or_sig = select(stdin_fut, sig_rx.recv());
    let net_step = match timeout(wait_dur, select(net_or_roam, in_or_sig)).await {
      Ok(Either::Left(net)) => {
        handle_net(&mut decoder, &mut stdout, &mut stderr, &mut roam, net).await?
      }
      Ok(Either::Right(Either::Left(Ok(Some(byte_li))))) => {
        let now = Instant::now();
        if conn
          .send(
            in_stream,
            ExecStreamFrame::Stdin(byte_li).encode_bytes(),
            false,
          )
          .await
          .is_ok()
        {
          roam.on_outbound(now, conn.srtt());
        }
        NetStep::Continue
      }
      Ok(Either::Right(Either::Left(_))) => {
        stdin_done = true;
        let _ = conn
          .send(in_stream, ExecStreamFrame::StdinEof.encode_bytes(), true)
          .await;
        NetStep::Continue
      }
      Ok(Either::Right(Either::Right(Ok(ClientSignal::Terminate)))) => NetStep::Exit(143),
      Ok(Either::Right(Either::Right(_))) | Err(_) => NetStep::Continue,
    };

    match net_step {
      NetStep::Continue => {}
      NetStep::Break => break,
      NetStep::Exit(code) => {
        exit_code = code;
        break;
      }
    }
  }

  sig_task.abort();
  if let Some(task) = stdin_task {
    task.abort();
  }
  drop(roam);
  let _ = stdout.flush();
  let _ = stderr.flush();
  let _ = conn.close().await;
  Ok(exit_code)
}

async fn handle_net<E>(
  decoder: &mut ExecFrameDecoder,
  stdout: &mut io::Stdout,
  stderr: &mut io::Stderr,
  roam: &mut RoamTracker,
  net: ExecNetEvt<E>,
) -> Result<NetStep> {
  match net {
    Either::Left(Some(chunk)) => {
      roam.reset();
      decoder.push(&chunk.data);
      Ok(match drain_exec_frames(decoder, stdout, stderr)? {
        Some(code) => NetStep::Exit(code),
        None => NetStep::Continue,
      })
    }
    Either::Left(None) => Ok(NetStep::Break),
    Either::Right(Either::Left(Some(_))) => {
      roam.reset();
      Ok(NetStep::Continue)
    }
    Either::Right(Either::Left(None)) => Ok(NetStep::Break),
    Either::Right(Either::Right(Ok((attempt_id, outcome)))) => {
      roam.on_attempt_finished(Instant::now(), attempt_id, outcome);
      Ok(NetStep::Continue)
    }
    Either::Right(Either::Right(Err(_))) => Ok(NetStep::Continue),
  }
}

fn drain_exec_frames(
  decoder: &mut ExecFrameDecoder,
  stdout: &mut io::Stdout,
  stderr: &mut io::Stderr,
) -> Result<Option<i32>> {
  while let Some(frame) = decoder.next_frame()? {
    match frame {
      ExecStreamFrame::Stdout(b) => {
        stdout.write_all(&b)?;
        stdout.flush()?;
      }
      ExecStreamFrame::Stderr(b) => {
        stderr.write_all(&b)?;
        stderr.flush()?;
      }
      ExecStreamFrame::Exit(code) => return Ok(Some(code)),
      _ => {}
    }
  }
  Ok(None)
}
