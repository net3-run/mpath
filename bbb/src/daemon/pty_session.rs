//! Daemon-side interactive PTY session loop and full-screen resync on attach.

use std::{
  cell::RefCell,
  future::pending,
  mem,
  rc::Rc,
  time::{Duration, Instant},
};

use bbb_term::{SspHost, UserAction, UserMsg, render_ansi};
use hio::{
  Either, select,
  sync::{AbortToken, Notify},
  time::timeout,
};
use mpath_codec::decode_exact;
use mpath_hio::MuxSessionHandle;

use super::{
  AttachHandoff, DEFAULT_DGRAM_MAX, DaemonState, HANDSHAKE_WAIT_MAX, IDLE_FALLBACK_TICK,
  MAX_PTY_DRAIN_BATCH, SERVER_KEEPALIVE, SILENCE_DISCONNECT,
};
use crate::{
  Error,
  pty::{PtyEvent, PtySession},
};

pub(super) struct PtyRunCtx {
  pub size: (u16, u16),
  pub idle_timeout_sec: u64,
  pub stop: AbortToken,
  pub initial_sid: u64,
  pub attach_slot: Rc<RefCell<Option<AttachHandoff>>>,
  pub attach_notify: Rc<Notify>,
}

/// Rebuilds `host` from a full-screen ANSI replay of its current screen.
///
/// The fresh host starts from the blank frame 0 every new [`bbb_term::SspClient`]
/// holds, so its next frame is a full-screen diff an attaching client can apply
/// without sharing any old snapshot.
fn force_full_sync(host: SspHost, exit_code: Option<i32>) -> SspHost {
  let mut ansi = Vec::new();
  let screen = host.current_screen();
  if screen.is_alt_screen() {
    ansi.extend_from_slice(b"\x1b[?1049h");
  }
  render_ansi(None, screen, &mut ansi);
  let now = Instant::now();
  let mut fresh = SspHost::new(screen.cols, screen.rows);
  let _ = fresh.push_pty_bytes(&ansi, now);
  if let Some(code) = exit_code {
    fresh.mark_exit(code, now);
  }
  fresh
}

pub(super) async fn run_pty_session(
  state: Rc<DaemonState>,
  handle: MuxSessionHandle,
  mut pty: PtySession,
  ctx: PtyRunCtx,
) {
  let (col_cnt, row_cnt) = ctx.size;
  let mut host = SspHost::new(col_cnt.max(1), row_cnt.max(1));
  let mut frame_li = Vec::new();
  let started_at = Instant::now();
  let mut last_contact = started_at;
  let mut last_ka = started_at;
  let mut exit_at: Option<Instant> = None;
  let mut exit_code_opt: Option<i32> = None;
  let mut exit_force_pending = false;
  let mut resync_pending = false;
  let mut established_exit_at: Option<Instant> = None;
  let mut pty_done = false;
  let mut ever_established = false;
  let mut cur_sid = ctx.initial_sid;
  let mut handle_opt = Some(handle);
  let mut input_full_warned = false;

  loop {
    if state.stop.is_aborted() || ctx.stop.is_aborted() {
      pty.terminate();
      break;
    }

    if let Some((new_handle, new_sid)) = ctx.attach_slot.borrow_mut().take() {
      if new_sid != cur_sid {
        state.mux.unregister(cur_sid);
        cur_sid = new_sid;
      }
      handle_opt = Some(new_handle);
      host = force_full_sync(host, exit_code_opt);
      resync_pending = true;
      last_contact = Instant::now();
    }

    let now = Instant::now();
    if let Some(ref h) = handle_opt {
      last_contact = last_contact.max(h.last_recv_at());
      if h.is_established() {
        ever_established = true;
      }
    }
    let silence = now.saturating_duration_since(last_contact);
    if ctx.idle_timeout_sec > 0 && silence >= Duration::from_secs(ctx.idle_timeout_sec) {
      log::info!(
        "bbb pty session timed out after {}s without contact",
        silence.as_secs()
      );
      pty.terminate();
      break;
    }
    if exit_at.is_some() {
      let is_est = handle_opt.as_ref().is_some_and(|h| h.is_established());
      if is_est {
        let est_ex = *established_exit_at.get_or_insert(now);
        if now.saturating_duration_since(est_ex) >= Duration::from_millis(800) {
          break;
        }
      } else if (handle_opt.is_none() && ever_established)
        || now.saturating_duration_since(started_at) >= HANDSHAKE_WAIT_MAX
      {
        break;
      }
    }

    let disconnected = silence > SILENCE_DISCONNECT;
    let wait_dur = if exit_at.is_some() {
      if handle_opt.as_ref().is_some_and(|h| h.is_established()) {
        let est_ex = *established_exit_at.get_or_insert(now);
        Duration::from_millis(800)
          .saturating_sub(now.saturating_duration_since(est_ex))
          .max(Duration::from_millis(1))
      } else {
        HANDSHAKE_WAIT_MAX
          .saturating_sub(now.saturating_duration_since(started_at))
          .max(Duration::from_millis(1))
      }
    } else if !disconnected && let Some(flush_at) = host.next_flush_at() {
      flush_at
        .saturating_duration_since(now)
        .max(Duration::from_millis(1))
    } else if ctx.idle_timeout_sec > 0 {
      Duration::from_secs(ctx.idle_timeout_sec)
        .saturating_sub(silence)
        .max(Duration::from_millis(1))
    } else {
      IDLE_FALLBACK_TICK
    };

    let dgram_fut = async {
      match handle_opt {
        Some(ref h) => h.recv_datagram().await,
        None => pending().await,
      }
    };
    let pty_fut = async {
      if pty_done {
        pending().await
      } else {
        pty.recv().await
      }
    };
    let stop_or_attach = select(state.wait_stop(&ctx.stop), ctx.attach_notify.notified());
    let io_fut = select(dgram_fut, pty_fut);

    if let Ok(ev) = timeout(wait_dur, select(stop_or_attach, io_fut)).await {
      match ev {
        Either::Left(Either::Left(())) => {
          pty.terminate();
          break;
        }
        Either::Left(Either::Right(())) => continue,
        Either::Right(Either::Left(Some(raw))) => {
          last_contact = Instant::now();
          dispatch_user_dgram(&raw, &mut host, &mut pty, &mut input_full_warned);
        }
        Either::Right(Either::Left(None)) => {
          // A client closed or detached: drop its transport handle while keeping the PTY alive
          // until `idle_timeout_sec` expires or `--attach` installs a new handle.
          handle_opt = None;
          state.mux.unregister(cur_sid);
          if pty_done && ever_established {
            break;
          }
        }
        Either::Right(Either::Right(Some(PtyEvent::Output(byte_li)))) => {
          let reply = host.push_pty_bytes(&byte_li, Instant::now());
          if !reply.is_empty() {
            let _ = pty.write(&reply);
          }
          for _ in 0..MAX_PTY_DRAIN_BATCH {
            let Some(more) = pty.try_recv() else {
              break;
            };
            match more {
              PtyEvent::Output(b) => {
                let rep = host.push_pty_bytes(&b, Instant::now());
                if !rep.is_empty() {
                  let _ = pty.write(&rep);
                }
              }
              PtyEvent::Exit(code) => {
                host.mark_exit(code, Instant::now());
                exit_code_opt = Some(code);
                exit_at = Some(Instant::now());
                exit_force_pending = true;
                pty_done = true;
                break;
              }
            }
          }
        }
        Either::Right(Either::Right(Some(PtyEvent::Exit(code)))) => {
          host.mark_exit(code, Instant::now());
          exit_code_opt = Some(code);
          exit_at = Some(Instant::now());
          exit_force_pending = true;
          pty_done = true;
        }
        Either::Right(Either::Right(None)) => {
          pty_done = true;
          if exit_at.is_none() {
            host.mark_exit(0, Instant::now());
            exit_code_opt = Some(0);
            exit_at = Some(Instant::now());
            exit_force_pending = true;
          }
        }
      }
    }

    let Some(ref h) = handle_opt else {
      continue;
    };
    let now = Instant::now();
    last_contact = last_contact.max(h.last_recv_at());
    if h.is_established() {
      ever_established = true;
    }
    if h.is_established() && now.saturating_duration_since(last_contact) <= SILENCE_DISCONNECT {
      let ka_due = now.saturating_duration_since(last_ka) >= SERVER_KEEPALIVE;
      if ka_due {
        last_ka = now;
      }
      let force = exit_force_pending || ka_due || mem::take(&mut resync_pending);
      exit_force_pending = false;
      let st = h.stats();
      let rtt_us = u64::try_from(st.srtt.as_micros()).unwrap_or(u64::MAX);
      host.poll_frame_into(&mut frame_li, now, DEFAULT_DGRAM_MAX, force, rtt_us);
      for frag in frame_li.drain(..) {
        let _ = h.try_send_datagram(frag);
      }
    }
  }
  if let Some(h) = handle_opt {
    let _ = h.close().await;
  }
  state.mux.unregister(cur_sid);
}

fn dispatch_user_dgram(
  raw: &[u8],
  host: &mut SspHost,
  pty: &mut PtySession,
  full_warned: &mut bool,
) {
  if let Ok(msg) = decode_exact::<UserMsg>(raw) {
    // Keystrokes decoded from one user datagram belong to the same tick: coalesce the run of
    // `Input` actions into one PTY write (the path may have queued hundreds of them) while
    // flushing before every `Resize` so event order is preserved.
    let mut input = [0u8; 512];
    let mut input_len = 0usize;
    for act in host.on_user_msg(&msg, Instant::now()) {
      match act {
        UserAction::Input(byte_li) => {
          if input_len == 0 && byte_li.len() >= input.len() {
            write_pty(pty, &byte_li, full_warned);
            continue;
          }
          for chunk in byte_li.chunks(input.len()) {
            if input_len + chunk.len() > input.len() {
              write_pty(pty, &input[..input_len], full_warned);
              input_len = 0;
            }
            input[input_len..input_len + chunk.len()].copy_from_slice(chunk);
            input_len += chunk.len();
          }
        }
        UserAction::Resize { col_cnt, row_cnt } => {
          if input_len > 0 {
            write_pty(pty, &input[..input_len], full_warned);
            input_len = 0;
          }
          let _ = pty.resize(col_cnt, row_cnt);
        }
      }
    }
    if input_len > 0 {
      write_pty(pty, &input[..input_len], full_warned);
    }
  }
}

/// Writes keystrokes to the child PTY, reporting a bounded-queue overflow only once per episode.
fn write_pty(pty: &mut PtySession, data: &[u8], full_warned: &mut bool) {
  match pty.write(data) {
    Ok(()) => *full_warned = false,
    Err(Error::Backpressure) => {
      if !*full_warned {
        *full_warned = true;
        log::warn!("bbb pty: single input frame exceeds the queue cap; dropping it");
      }
    }
    Err(_) => {}
  }
}
