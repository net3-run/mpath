//! Interactive PTY client loop: SSP input, prediction overlay and precise idle wakeups.

use std::{
  io::{self, Write},
  time::{Duration, Instant},
};

use bbb_term::{PredictMode, PredictionEngine, Screen, SspClient, StatusBanner, render_ansi};
use hio::{Either, chan::mpsc, select, spawn_local, time::timeout};
use memchr::memchr;

use super::{
  ClientConn, SessionIo,
  roam::{ROAM_DONE_FINISHED, RoamTracker},
  spawn_stdin_reader,
};
use crate::{
  Result,
  cli::encode_uuid_hex,
  status::ClientPub,
  tty::{
    ClientSignal, enter_raw_mode, local_tty_info, stdin_is_tty, watch_client_resume,
    watch_client_signal,
  },
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(3);
const ACK_DELAY: Duration = Duration::from_millis(25);
const ACK_COALESCE_FRAMES: u32 = 4;
/// Retransmission interval for unacknowledged keystrokes.
const RESEND_INTERVAL: Duration = Duration::from_millis(120);
/// Byte that introduces a local control sequence (`Ctrl-^`).
const CTRL_PREFIX: u8 = 0x1E;

/// Owns the local terminal screen buffers and guarantees alt-screen/mode cleanup on drop.
struct TermRenderer {
  stdout: io::Stdout,
  prev_view: Screen,
  overlay_view: Screen,
  has_prev: bool,
  ansi_buf: Vec<u8>,
  alt_entered: bool,
  ever_kbd: bool,
}

impl TermRenderer {
  fn new(col_cnt: u16, row_cnt: u16) -> Self {
    Self {
      stdout: io::stdout(),
      prev_view: Screen::new(col_cnt, row_cnt),
      overlay_view: Screen::new(col_cnt, row_cnt),
      has_prev: false,
      ansi_buf: Vec::with_capacity(4096),
      alt_entered: false,
      ever_kbd: false,
    }
  }

  fn enter_alt_screen(&mut self) {
    let _ = self.stdout.write_all(b"\x1b[?1049h\x1b[2J\x1b[H");
    let _ = self.stdout.flush();
    self.alt_entered = true;
  }

  fn leave_alt_screen(&mut self) {
    if !self.alt_entered {
      return;
    }
    self.alt_entered = false;
    let _ = self.stdout.write_all(
      b"\x1b[?2026l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[?1l\x1b>\x1b[>4;0m",
    );
    if self.ever_kbd {
      let _ = self.stdout.write_all(b"\x1b[=0;1u");
    }
    let _ = self
      .stdout
      .write_all(b"\x1b[?25h\x1b[0m\x1b[?1049l\x1b[0 q");
    let _ = self.stdout.flush();
  }

  fn render(&mut self, base: &Screen, pred: &PredictionEngine, banner_opt: Option<&StatusBanner>) {
    self.ansi_buf.clear();
    let prev_ref = self.has_prev.then_some(&self.prev_view);
    if pred.has_overlay(base, banner_opt) {
      self.overlay_view.clone_from(base);
      pred.apply_overlay(&mut self.overlay_view, banner_opt, Instant::now());
      render_ansi(prev_ref, &self.overlay_view, &mut self.ansi_buf);
      self.prev_view.clone_from(&self.overlay_view);
    } else {
      render_ansi(prev_ref, base, &mut self.ansi_buf);
      self.prev_view.clone_from(base);
    }
    if !self.ansi_buf.is_empty() {
      let _ = self.stdout.write_all(&self.ansi_buf);
      let _ = self.stdout.flush();
    }
    self.has_prev = true;
  }
}

impl Drop for TermRenderer {
  fn drop(&mut self) {
    self.leave_alt_screen();
  }
}

pub(super) async fn run_pty_client(
  conn: ClientConn,
  io: SessionIo,
  size: (u16, u16),
  predict_mode: PredictMode,
  print_on_exit: bool,
) -> Result<i32> {
  let SessionIo {
    key,
    srv_udp_li,
    tcp_sa_li,
    stat_ctx,
    reconnect,
  } = io;
  let (col_cnt, row_cnt) = size;
  let uuid = stat_ctx.uuid;
  let is_tty = stdin_is_tty();
  let (mut stdin_rx, stdin_task) = spawn_stdin_reader()?;
  // Declare `raw_guard` before `renderer` so any early return leaves alt-screen before restoring termios.
  let mut raw_guard = if is_tty {
    Some(enter_raw_mode()?)
  } else {
    None
  };
  let mut renderer = TermRenderer::new(col_cnt, row_cnt);
  renderer.enter_alt_screen();

  let (sig_tx, mut sig_rx) = mpsc::bounded_async(16);
  let resume_task = spawn_local(watch_client_resume(sig_tx.clone()));
  let sig_task = spawn_local(watch_client_signal(sig_tx, true));
  let (roam_done_tx, mut roam_done_rx) = mpsc::bounded_async(8);

  let mut ssp = SspClient::new(col_cnt, row_cnt);
  let mut pred = PredictionEngine::new(predict_mode);
  let mut emit_buf = Vec::new();
  let mut ever_alt_screen = false;
  let mut ctrl_prefix_pending = false;
  let mut last_hb = Instant::now();
  let mut ack_pending_since: Option<Instant> = None;
  let mut unacked_frame_cnt = 0u32;
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa_li, reconnect);
  let mut stat_pub = ClientPub::new(stat_ctx);
  let mut last_banner_text: Option<String> = None;
  let mut exit_code = 0i32;
  let mut detached = false;

  // Notify server immediately on connect (and sync attaching terminal dimensions if resized while detached).
  if is_tty {
    let info = local_tty_info();
    if info.col > 0 && info.row > 0 && (info.col, info.row) != (col_cnt, row_cnt) {
      let _ = ssp.queue_resize(info.col, info.row);
    }
  }
  if let Some(pkt) = ssp.build_user_msg(true, Instant::now()) {
    let _ = conn.try_send_datagram(pkt);
  }

  loop {
    let now = Instant::now();
    roam.sync_recv(conn.last_recv_at());
    pred.update_srtt(conn.srtt());
    stat_pub.tick(
      &conn,
      super::session_phase(&conn, &roam),
      roam.attempt_cnt_u16(),
      roam.retry_sec(),
    );

    // Heartbeat, delayed-ACK expiry, or unacknowledged keystroke retransmission keeps SSP alive.
    let ack_due = ack_pending_since.is_some_and(|s| now.saturating_duration_since(s) >= ACK_DELAY);
    let pending_resend = ssp.needs_resend(now, Duration::ZERO);
    let resend_due = pending_resend && now.saturating_duration_since(last_hb) >= RESEND_INTERVAL;
    let hb_due = now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL;
    if (ack_due || hb_due || resend_due)
      && flush_user_msg(
        &conn,
        &mut ssp,
        true,
        now,
        &mut last_hb,
        &mut ack_pending_since,
        &mut unacked_frame_cnt,
      )
      && (hb_due || resend_due)
    {
      roam.on_outbound(now, conn.srtt());
    }

    let silence = now.saturating_duration_since(conn.last_recv_at());
    let mut banner = roam.status_banner(silence, now);
    if roam.due(now) {
      roam.start_recovery(conn.path_adder(), roam_done_tx.clone());
      banner = roam.status_banner(silence, now);
      if let Some(ref b) = banner
        && last_banner_text.as_deref() != Some(b.text.as_str())
      {
        last_banner_text = Some(b.text.clone());
        renderer.render(ssp.screen(), &pred, Some(b));
      }
    }

    // Sleep only until the next real deadline: a healthy idle session wakes for its
    // 3 s heartbeat instead of a fixed 250 ms poll tick.
    let mut next = last_hb + HEARTBEAT_INTERVAL;
    if let Some(since) = ack_pending_since {
      next = next.min(since + ACK_DELAY);
    }
    if pending_resend {
      next = next.min(last_hb + RESEND_INTERVAL);
    }
    if let Some(at) = roam.next_deadline(now, conn.last_recv_at()) {
      next = next.min(at);
    }
    let wait_dur = next
      .saturating_duration_since(now)
      .clamp(Duration::from_millis(1), HEARTBEAT_INTERVAL);

    let net_fut = select(conn.recv_datagram(), roam_done_rx.recv());
    let in_fut = select(stdin_rx.recv(), sig_rx.recv());
    if let Ok(ev) = timeout(wait_dur, select(net_fut, in_fut)).await {
      match ev {
        Either::Left(Either::Left(Some(frag))) => {
          roam.reset();
          banner = None;
          if let Ok(Some(update)) = ssp.on_wire_fragment(&frag) {
            ever_alt_screen |= ssp.screen().is_alt_screen();
            renderer.ever_kbd |= ssp.screen().kbd_flags() != 0;
            let now = Instant::now();
            unacked_frame_cnt = unacked_frame_cnt.saturating_add(1);
            if ack_pending_since.is_none() {
              ack_pending_since = Some(now);
            }
            if unacked_frame_cnt >= ACK_COALESCE_FRAMES || update.exit_code.is_some() {
              let _ = flush_user_msg(
                &conn,
                &mut ssp,
                true,
                now,
                &mut last_hb,
                &mut ack_pending_since,
                &mut unacked_frame_cnt,
              );
            }
            pred.cull(ssp.screen(), update.echo_ack, now);
            last_banner_text = None;
            renderer.render(ssp.screen(), &pred, None);
            if let Some(code) = update.exit_code {
              exit_code = code;
              break;
            }
          } else if last_banner_text.take().is_some() {
            renderer.render(ssp.screen(), &pred, None);
          }
        }
        Either::Left(Either::Left(None)) => break,
        Either::Left(Either::Right(Ok((attempt_id, outcome)))) => {
          let now = Instant::now();
          let was_reconnecting = roam.reconnecting();
          roam.on_attempt_finished(now, attempt_id, outcome);
          // A finished attempt may have installed a fresh path. Send one SSP
          // heartbeat so the peer sees the new lane immediately instead of
          // waiting up to a full 3 s heartbeat interval.
          if was_reconnecting && !roam.reconnecting() && outcome == ROAM_DONE_FINISHED {
            let _ = flush_user_msg(
              &conn,
              &mut ssp,
              true,
              now,
              &mut last_hb,
              &mut ack_pending_since,
              &mut unacked_frame_cnt,
            );
          }
        }
        Either::Left(Either::Right(Err(_))) => {}
        Either::Right(Either::Left(Ok(Some(raw_byte_li)))) => {
          let raw = raw_byte_li.as_ref();
          let mut quit = false;
          // Fast path: normal typing has no local control prefix, so the bytes go
          // straight from the stdin buffer into SSP without a scanned copy.
          let emit: &[u8] = if !ctrl_prefix_pending && memchr(CTRL_PREFIX, raw).is_none() {
            raw
          } else {
            emit_buf.clear();
            emit_buf.reserve(raw.len());
            let mut pos = 0usize;
            while pos < raw.len() {
              if ctrl_prefix_pending {
                ctrl_prefix_pending = false;
                match raw[pos] {
                  b'.' => {
                    quit = true;
                    break;
                  }
                  b'd' => {
                    detached = true;
                    break;
                  }
                  CTRL_PREFIX => emit_buf.push(CTRL_PREFIX),
                  other => {
                    emit_buf.push(CTRL_PREFIX);
                    emit_buf.push(other);
                  }
                }
                pos += 1;
              } else {
                match memchr(CTRL_PREFIX, &raw[pos..]) {
                  None => {
                    emit_buf.extend_from_slice(&raw[pos..]);
                    break;
                  }
                  Some(off) => {
                    let end = pos + off;
                    emit_buf.extend_from_slice(&raw[pos..end]);
                    ctrl_prefix_pending = true;
                    pos = end + 1;
                  }
                }
              }
            }
            &emit_buf
          };
          if !emit.is_empty() {
            let now = Instant::now();
            let seq = ssp.queue_key(emit);
            pred.on_user_bytes(emit, ssp.screen(), seq, now);
            if flush_user_msg(
              &conn,
              &mut ssp,
              false,
              now,
              &mut last_hb,
              &mut ack_pending_since,
              &mut unacked_frame_cnt,
            ) {
              roam.on_outbound(now, conn.srtt());
            }
            if !quit && !detached {
              last_banner_text = banner.as_ref().map(|b| b.text.clone());
              renderer.render(ssp.screen(), &pred, banner.as_ref());
            }
          }
          if quit || detached {
            break;
          }
        }
        Either::Right(Either::Left(_)) => break,
        Either::Right(Either::Right(Ok(ClientSignal::Resize(c, r)))) => {
          let now = Instant::now();
          let _ = ssp.queue_resize(c, r);
          // `render_ansi` already emits a full screen redraw when `prev_view` dimensions differ,
          // so keeping `has_prev` avoids replaying already-delivered `osc_li` entries.
          if flush_user_msg(
            &conn,
            &mut ssp,
            false,
            now,
            &mut last_hb,
            &mut ack_pending_since,
            &mut unacked_frame_cnt,
          ) {
            roam.on_outbound(now, conn.srtt());
          }
        }
        Either::Right(Either::Right(Ok(ClientSignal::Redraw))) => {
          if raw_guard.take().is_some() {
            raw_guard = Some(enter_raw_mode()?);
          }
          renderer.enter_alt_screen();
          let info = local_tty_info();
          let now = Instant::now();
          if info.col > 0 && info.row > 0 {
            let _ = ssp.queue_resize(info.col, info.row);
          }
          if flush_user_msg(
            &conn,
            &mut ssp,
            true,
            now,
            &mut last_hb,
            &mut ack_pending_since,
            &mut unacked_frame_cnt,
          ) {
            roam.on_wake_probe(now);
          }
          // Force `render_ansi` to take `full_redraw` (`prev.cols != next.cols`) while preserving
          // `prev_view.osc_seq` and `bell_cnt` so wake-up redraws do not replay old OSC payloads.
          if renderer.has_prev {
            renderer.prev_view.cols = 0;
          }
          renderer.render(ssp.screen(), &pred, banner.as_ref());
        }
        Either::Right(Either::Right(Ok(ClientSignal::Terminate))) => {
          if exit_code == 0 {
            exit_code = 143;
          }
          break;
        }
        Either::Right(Either::Right(Err(_))) => {}
      }
    } else if let Some(ref b) = banner {
      if last_banner_text.as_deref() != Some(b.text.as_str()) {
        last_banner_text = Some(b.text.clone());
        renderer.render(ssp.screen(), &pred, Some(b));
      }
    } else if last_banner_text.take().is_some() {
      renderer.render(ssp.screen(), &pred, None);
    }
  }

  resume_task.abort();
  sig_task.abort();
  if let Some(task) = stdin_task {
    task.abort();
  }
  drop(roam);
  // Restore alt-screen and original termios (`OPOST` / console newline mode) before printing
  // primary screen lines or the detach notice so `\n` returns to column 0.
  drop(renderer);
  drop(raw_guard);
  let mut stdout = io::stdout();
  if print_on_exit && !ever_alt_screen && ssp.has_synced() {
    print_primary_screen_line_li(&mut stdout, ssp.screen());
  }
  if detached {
    let _ = writeln!(
      stdout,
      "bbb: 已分离会话（守护进程继续运行），可用 bbb --attach {} 重新连接",
      encode_uuid_hex(&uuid)
    );
  }
  let _ = stdout.flush();
  if !detached {
    let _ = conn.close().await;
  }
  Ok(exit_code)
}

#[expect(
  clippy::too_many_arguments,
  reason = "user frame flush needs the connection, SSP state, and heartbeat bookkeeping"
)]
fn flush_user_msg(
  conn: &ClientConn,
  ssp: &mut SspClient,
  heartbeat: bool,
  now: Instant,
  last_hb: &mut Instant,
  ack_pending_since: &mut Option<Instant>,
  unacked_frame_cnt: &mut u32,
) -> bool {
  if let Some(pkt) = ssp.build_user_msg(heartbeat, now) {
    *last_hb = now;
    *ack_pending_since = None;
    *unacked_frame_cnt = 0;
    let _ = conn.try_send_datagram(pkt);
    return true;
  }
  false
}

fn print_primary_screen_line_li(stdout: &mut io::Stdout, screen: &Screen) {
  let line_li: Vec<String> = screen
    .active_row_iter()
    .map(|row| {
      let mut line = String::new();
      for (col_idx, cell) in row.cell_li.iter().enumerate() {
        if cell.is_wide_cont() {
          continue;
        }
        line.push(cell.ch);
        if let Ok(col) = u16::try_from(col_idx)
          && let Some(gr) = row.gr_at(col)
        {
          line.push_str(gr);
        }
      }
      line.truncate(line.trim_end().len());
      line
    })
    .collect();
  if let Some(last_idx) = line_li.iter().rposition(|s| !s.is_empty()) {
    for line in &line_li[..=last_idx] {
      let _ = writeln!(stdout, "{line}");
    }
  }
}
