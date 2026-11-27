use std::time::{Duration, Instant};

use aok::{OK, Result};
use bbb_term::{
  Color, PredictMode, PredictionEngine, Screen, SspClient, SspHost, StatusBanner, UserAction,
  UserMsg, VtParser, apply_diff, attr, diff_screen, render_ansi,
};
use ctor::ctor;
use mpath_codec::{Decode, Reader};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

fn row_text(screen: &Screen, row_idx: usize) -> String {
  screen.active_row_li()[row_idx]
    .cell_li
    .iter()
    .filter(|c| !c.is_wide_cont())
    .map(|c| c.ch)
    .collect::<String>()
    .trim_end()
    .to_string()
}

#[test]
fn vt_parser_cjk_sgr_scroll_alt_and_dsr() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(20, 6);
  let mut reply = Vec::new();

  // UTF-8 CJK + 24-bit RGB + bold + DSR 6n
  parser.feed(
    b"\x1b[1;38;2;255;128;0mHi\xe4\xb8\xad\xe6\x96\x87\x1b[0m\x1b[6n",
    &mut screen,
    &mut reply,
  );
  assert_eq!(row_text(&screen, 0), "Hi中文");
  let row0 = &screen.active_row_li()[0];
  assert_eq!(row0.cell_li[0].fg, Color::rgb(255, 128, 0).0);
  assert_ne!(row0.cell_li[0].attr & attr::BOLD, 0);
  assert_eq!(row0.cell_li[2].width, 2);
  assert!(row0.cell_li[3].is_wide_cont());
  assert_eq!(reply, b"\x1b[1;7R");

  // Scroll region & alternate screen
  parser.feed(b"\x1b[?1049h\x1b[2;1HAltLine", &mut screen, &mut reply);
  assert!(screen.is_alt_screen());
  assert_eq!(row_text(&screen, 1), "AltLine");
  parser.feed(b"\x1b[?1049l", &mut screen, &mut reply);
  assert!(!screen.is_alt_screen());
  // Primary DA and Secondary DA responses for fish/modern shells.
  let mut da_reply = Vec::new();
  parser.feed(b"\x1b[c\x1b[>c", &mut screen, &mut da_reply);
  assert_eq!(da_reply, b"\x1b[?62;1;2;6;22c\x1b[>0;10;1c");
  OK
}

#[test]
fn diff_apply_and_render_ansi_roundtrip() -> Result<()> {
  let mut parser = VtParser::new();
  let mut s1 = Screen::new(40, 12);
  let mut reply = Vec::new();
  for i in 0..15u32 {
    parser.feed(
      format!("line-{i}: \x1b[32mgreen\x1b[0m\r\n").as_bytes(),
      &mut s1,
      &mut reply,
    );
  }
  let mut s2 = s1.clone();
  parser.feed(b"new-bottom-line\r\nmore", &mut s2, &mut reply);

  // apply_diff(s1, diff_screen(s1, s2)) == s2
  let diff = diff_screen(Some(&s1), &s2);
  assert!(diff.scroll_opt.is_some());
  let mut applied = s1.clone();
  apply_diff(&mut applied, &diff)?;
  assert_eq!(applied.active_row_li().len(), s2.active_row_li().len());
  for (a, b) in applied
    .active_row_li()
    .iter()
    .zip(s2.active_row_li().iter())
  {
    assert_eq!(a.cell_li, b.cell_li);
  }
  assert_eq!(applied.cursor.col, s2.cursor.col);
  assert_eq!(applied.cursor.row, s2.cursor.row);

  // render_ansi replay into fresh terminal matches cell contents
  let mut ansi = Vec::new();
  render_ansi(None, &s1, &mut ansi);
  render_ansi(Some(&s1), &s2, &mut ansi);
  let mut replayed = Screen::new(40, 12);
  let mut p2 = VtParser::new();
  p2.feed(&ansi, &mut replayed, &mut reply);
  for (a, b) in replayed
    .active_row_li()
    .iter()
    .zip(s2.active_row_li().iter())
  {
    assert_eq!(a.cell_li, b.cell_li);
  }
  assert_eq!(replayed.cursor.col, s2.cursor.col);
  assert_eq!(replayed.cursor.row, s2.cursor.row);
  OK
}

#[test]
fn ssp_fragment_loss_and_prediction_confirm_rollback() -> Result<()> {
  let mut host = SspHost::new(60, 16);
  let mut cli = SspClient::new(60, 16);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  let t0 = Instant::now();

  pred.update_srtt(Duration::from_millis(120));
  assert!(pred.is_active());

  // Local prediction types "abc"
  let seq = cli.queue_key(b"abc");
  pred.on_user_bytes(b"abc", cli.screen(), seq, t0);
  let mut view = cli.screen().clone();
  pred.apply_overlay(
    &mut view,
    Some(&StatusBanner {
      text: "bbb: Last contact 3 s ago".to_string(),
    }),
    t0,
  );
  assert_eq!(view.active_row_li()[0].cell_li[0].ch, 'b'); // top status banner row 0

  // Apply without banner to inspect predicted cells at row 0
  let mut view_no_banner = cli.screen().clone();
  pred.apply_overlay(&mut view_no_banner, None, t0);
  assert_eq!(row_text(&view_no_banner, 0), "abc");
  assert_ne!(
    view_no_banner.active_row_li()[0].cell_li[0].attr & attr::UNDERLINE,
    0
  );

  // Host receives user msg, echoes "abc", and emits big output across multiple fragments.
  let user_msg_bytes = cli.build_user_msg(false, t0).expect("msg");
  let mut r = Reader::new(&user_msg_bytes);
  let user_msg = UserMsg::decode(&mut r)?;
  let action_li = host.on_user_msg(&user_msg);
  assert_eq!(action_li.len(), 1);
  host.push_pty_bytes(b"abc", t0);

  // Also emit enough unique styled content so frame #1 spans >= 2 fragments at MTU 280.
  let mut bulk = String::new();
  for idx in 0..16u32 {
    bulk.push_str(&format!(
      "\r\n\x1b[38;2;{};{};{}mrow-{idx}-payload-alpha-beta-{idx:04x}\x1b[0m",
      (idx * 17) % 250,
      (idx * 53) % 250,
      (idx * 97) % 250,
    ));
  }
  host.push_pty_bytes(bulk.as_bytes(), t0);

  // Produce fragmented frame #1, drop fragment 0, then produce newer frame #2 and deliver all.
  let frag_old_li = host.poll_frame_li(t0 + Duration::from_millis(20), 280, true);
  assert!(frag_old_li.len() >= 2);

  let t1 = t0 + Duration::from_millis(40);
  host.push_pty_bytes(b"\x1b[2J\x1b[Habc\r\nline1\r\nline2", t1);
  let frag_new_li = host.poll_frame_li(t1 + Duration::from_millis(20), 280, true);

  // Feed partial old fragment then newer complete fragments -> converges without stall.
  assert!(cli.on_wire_fragment(&frag_old_li[0])?.is_none());
  let mut updated = None;
  for f in &frag_new_li {
    if let Some(u) = cli.on_wire_fragment(f)? {
      updated = Some(u);
    }
  }
  let updated = updated.expect("frame 2 applied");
  assert_eq!(updated.echo_ack, seq);

  pred.cull(cli.screen(), updated.echo_ack, t1);
  let mut final_view = cli.screen().clone();
  pred.apply_overlay(&mut final_view, None, t1);
  assert_eq!(row_text(&final_view, 0), "abc");
  assert_eq!(row_text(&final_view, 1), "line1");
  assert_eq!(row_text(&final_view, 2), "line2");
  // Confirmed prediction clears underline.
  assert_eq!(
    final_view.active_row_li()[0].cell_li[0].attr & attr::UNDERLINE,
    0
  );

  // Password prompt mismatch rollback: client types "sec", host does not echo.
  let t2 = t1 + Duration::from_millis(30);
  let seq2 = cli.queue_key(b"sec");
  pred.on_user_bytes(b"sec", cli.screen(), seq2, t2);
  let msg2_bytes = cli.build_user_msg(false, t2).expect("msg2");
  let mut r2 = Reader::new(&msg2_bytes);
  let msg2 = UserMsg::decode(&mut r2)?;
  let _ = host.on_user_msg(&msg2);
  // Host stays silent except echo_ack update
  let frag_pw_li = host.poll_frame_li(t2 + Duration::from_millis(20), 1024, true);
  for f in &frag_pw_li {
    if let Some(u) = cli.on_wire_fragment(f)? {
      pred.cull(cli.screen(), u.echo_ack, t2 + Duration::from_millis(20));
    }
  }
  let mut pw_view = cli.screen().clone();
  pred.apply_overlay(&mut pw_view, None, t2 + Duration::from_millis(20));
  assert_eq!(row_text(&pw_view, 2), "line2");
  OK
}

#[test]
fn ssp_user_msg_retransmit_no_dup_and_host_base_snap() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let mut cli = SspClient::new(40, 8);
  let t0 = Instant::now();

  // Key 1 followed by Key 2 while Key 1's echo_ack was not received yet.
  let _s1 = cli.queue_key(b"A");
  let msg1_bytes = cli.build_user_msg(false, t0).expect("m1");
  let msg1 = UserMsg::decode(&mut Reader::new(&msg1_bytes))?;
  assert_eq!(
    host.on_user_msg(&msg1),
    vec![UserAction::Input(b"A".to_vec())]
  );

  // Client queues Key 2; build_user_msg includes both Key 1 and Key 2 since echo_ack==0.
  let s2 = cli.queue_key(b"B");
  let msg2_bytes = cli
    .build_user_msg(false, t0 + Duration::from_millis(5))
    .expect("m2");
  let msg2 = UserMsg::decode(&mut Reader::new(&msg2_bytes))?;
  // Host MUST NOT re-deliver Key 1! Only Key 2 should be emitted.
  assert_eq!(
    host.on_user_msg(&msg2),
    vec![UserAction::Input(b"B".to_vec())]
  );

  // Frame 1 writes "X", client applies Frame 1, but client's ACK for Frame 1 is lost.
  host.push_pty_bytes(b"X", t0);
  let f1_li = host.poll_frame_li(t0 + Duration::from_millis(20), 1024, true);
  for f in &f1_li {
    let _ = cli.on_wire_fragment(f)?;
  }
  assert_eq!(row_text(cli.screen(), 0), "X");

  // Host clears row 0 and prints "Y" (still diffing against old_num=0 because ACK was lost).
  let t1 = t0 + Duration::from_millis(30);
  host.push_pty_bytes(b"\x1b[2K\rY", t1);
  let f2_li = host.poll_frame_li(t1 + Duration::from_millis(20), 1024, true);
  let mut last_up = None;
  for f in &f2_li {
    if let Some(u) = cli.on_wire_fragment(f)? {
      last_up = Some(u);
    }
  }
  assert_eq!(last_up.expect("f2").echo_ack, s2);
  // Client diffed from snap 0 -> clean "Y" with zero ghost "X".
  assert_eq!(row_text(cli.screen(), 0), "Y");
  OK
}
