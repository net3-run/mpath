use std::{
  mem::size_of,
  rc::Rc,
  slice::from_ref,
  time::{Duration, Instant},
};

use aok::{OK, Result};
use bbb_term::{
  Cell, Color, DictEncoder, Error, FrameCodec, HostFrame, PredictMode, PredictionEngine, RowBuf,
  Screen, SspClient, SspHost, StatusBanner, UserAction, UserEvent, UserMsg, VtParser, attr,
  decode_apply_diff, encode_diff_into, encode_diff_to_vec, render_ansi, shared_blank_row,
  term_mode,
};
use ctor::ctor;
use mpath_codec::{Decode, Encode, Reader, Writer};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

fn row_text(screen: &Screen, row_idx: usize) -> String {
  screen
    .row(row_idx)
    .cell_li
    .iter()
    .filter(|c| !c.is_wide_cont())
    .map(|c| c.ch)
    .collect::<String>()
    .trim_end()
    .to_string()
}

fn assert_render_roundtrip(prev: &Screen, next: &Screen, label: &str) {
  let mut ansi = Vec::new();
  render_ansi(None, prev, &mut ansi);
  render_ansi(Some(prev), next, &mut ansi);
  let mut got = Screen::new(next.cols, next.rows);
  let mut rep = Vec::new();
  VtParser::new().feed(&ansi, &mut got, &mut rep);
  for r in 0..usize::from(next.rows) {
    let got_row = got.row(r);
    let next_row = next.row(r);
    for c in 0..usize::from(next.cols) {
      let gc = got_row.cell_li[c];
      let nc = next_row.cell_li[c];
      assert_eq!(
        (gc.ch, gc.attr, got.style_tab.get(gc.style_id)),
        (nc.ch, nc.attr, next.style_tab.get(nc.style_id)),
        "{label} row {r} col {c} ({}x{})\nansi: {:?}",
        next.cols,
        next.rows,
        String::from_utf8_lossy(&ansi)
      );
    }
    assert_eq!(
      got_row.extra,
      next_row.extra,
      "{label} extra row {r} ({}x{})\nansi: {:?}",
      next.cols,
      next.rows,
      String::from_utf8_lossy(&ansi)
    );
  }
  assert_eq!(
    (got.cursor.row, got.cursor.col),
    (next.cursor.row, next.cursor.col),
    "{label} cursor ({}x{})\nansi: {:?}",
    next.cols,
    next.rows,
    String::from_utf8_lossy(&ansi)
  );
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
  let row0 = screen.row(0);
  assert_eq!(screen.cell_style(0, 0).fg, Color::rgb(255, 128, 0).0);
  assert_ne!(row0.cell_li[0].attr & attr::BOLD, 0);
  assert_eq!(row0.cell_li[2].width(), 2);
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

  // decode_apply_diff(s1, encode_diff_into(s1, s2)) == s2
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&s1), &s2, &mut wire)?;
  let mut applied = s1.clone();
  decode_apply_diff(&mut applied, &mut Reader::new(&wire))?;
  assert_eq!(applied.active_buf().len(), s2.active_buf().len());
  for (a, b) in applied.active_row_iter().zip(s2.active_row_iter()) {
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
  for (a, b) in replayed.active_row_iter().zip(s2.active_row_iter()) {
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
  assert_eq!(view.row(0).cell_li[0].ch, 'b'); // top status banner row 0

  // Apply without banner to inspect predicted cells at row 0
  let mut view_no_banner = cli.screen().clone();
  pred.apply_overlay(&mut view_no_banner, None, t0);
  assert_eq!(row_text(&view_no_banner, 0), "abc");
  assert_ne!(view_no_banner.row(0).cell_li[0].attr & attr::UNDERLINE, 0);

  // Host receives user msg, echoes "abc", and emits big output across multiple fragments.
  let user_msg_bytes = cli.build_user_msg(false, t0).expect("msg");
  let mut r = Reader::new(&user_msg_bytes);
  let user_msg = UserMsg::decode(&mut r)?;
  let action_li = host.on_user_msg(&user_msg, t0);
  assert_eq!(action_li.len(), 1);
  host.push_pty_bytes(b"abc", t0);

  // Also emit enough unique styled content so frame #1 spans >= 2 fragments at MTU 280.
  let mut bulk = String::new();
  for idx in 0..16u32 {
    let h1 = idx.wrapping_mul(0x9E37_79B9).rotate_left(7) ^ 0xA55A_1234;
    let h2 = h1.wrapping_mul(0x85EB_CA6B).rotate_left(13) ^ 0x5A5A_4321;
    bulk.push_str(&format!(
      "\r\n\x1b[38;2;{};{};{}m{idx:02}:{h1:08x}:{h2:08x}:payload\x1b[0m",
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
  assert_eq!(final_view.row(0).cell_li[0].attr & attr::UNDERLINE, 0);

  // Password prompt mismatch rollback: client types "sec", host does not echo.
  let t2 = t1 + Duration::from_millis(30);
  let seq2 = cli.queue_key(b"sec");
  pred.on_user_bytes(b"sec", cli.screen(), seq2, t2);
  let msg2_bytes = cli.build_user_msg(false, t2).expect("msg2");
  let mut r2 = Reader::new(&msg2_bytes);
  let msg2 = UserMsg::decode(&mut r2)?;
  let _ = host.on_user_msg(&msg2, t2);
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
    host.on_user_msg(&msg1, t0),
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
    host.on_user_msg(&msg2, t0 + Duration::from_millis(5)),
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

#[test]
fn vt_decscusr_colon_sgr_decrqm_kitty_osc_and_predict_csi() -> Result<()> {
  let mut host = SspHost::new(40, 10);
  let mut cli = SspClient::new(40, 10);
  let mut prev = Screen::new(40, 10);
  let t0 = Instant::now();

  // 1. Standalone DECSCUSR `\e[6 q` (beam cursor) triggers dirty frame sync and renders `\e[6 q`.
  let reply = host.push_pty_bytes(b"\x1b[6 q", t0);
  assert!(reply.is_empty());
  assert_eq!(host.current_screen().cursor_style, 6);
  let f1_li = host.poll_frame_li(t0 + Duration::from_millis(20), 1024, false);
  assert!(!f1_li.is_empty());
  for f in &f1_li {
    let _ = cli.on_wire_fragment(f)?;
  }
  assert_eq!(cli.screen().cursor_style, 6);
  let mut ansi1 = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut ansi1);
  let s1 = String::from_utf8(ansi1)?;
  assert!(s1.starts_with("\x1b[?2026h"));
  assert!(s1.ends_with("\x1b[?2026l"));
  assert!(s1.contains("\x1b[6 q"));
  prev = cli.screen().clone();

  // Identical state emits zero bytes.
  let mut empty_ansi = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut empty_ansi);
  assert!(empty_ansi.is_empty());

  // Switching beam -> steady block (`\x1b[2 q`) -> default (`\x1b[ q`).
  host.push_pty_bytes(b"\x1b[2 q", t0 + Duration::from_millis(30));
  for f in host.poll_frame_li(t0 + Duration::from_millis(50), 1024, false) {
    let _ = cli.on_wire_fragment(&f)?;
  }
  assert_eq!(cli.screen().cursor_style, 2);
  let mut ansi2 = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut ansi2);
  assert!(String::from_utf8(ansi2)?.contains("\x1b[2 q"));
  prev = cli.screen().clone();

  host.push_pty_bytes(b"\x1b[ q", t0 + Duration::from_millis(60));
  for f in host.poll_frame_li(t0 + Duration::from_millis(80), 1024, false) {
    let _ = cli.on_wire_fragment(&f)?;
  }
  assert_eq!(cli.screen().cursor_style, 0);
  let mut ansi3 = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut ansi3);
  assert!(String::from_utf8(ansi3)?.contains("\x1b[0 q"));
  prev = cli.screen().clone();

  // 2. Colon SGR (`4:3` curly underline, `38:2::R:G:B`, `58:2::R:G:B`), `CSI 21 m` double underline.
  host.push_pty_bytes(
    b"\x1b[4:3;38:2::255:128:0;58:2::0:255:0mHi\x1b[0m\x1b[21mD\x1b[0m",
    t0 + Duration::from_millis(90),
  );
  for f in host.poll_frame_li(t0 + Duration::from_millis(110), 1024, true) {
    let _ = cli.on_wire_fragment(&f)?;
  }
  let row0 = cli.screen().row(0);
  assert_eq!(row0.cell_li[0].ch, 'H');
  assert_eq!(cli.screen().cell_style(0, 0).fg, Color::rgb(255, 128, 0).0);
  assert_eq!(attr::underline_style(row0.cell_li[0].attr), attr::UL_CURLY);
  assert_eq!(row0.cell_li[0].attr & (attr::DIM | attr::BLINK), 0);
  assert_eq!(attr::underline_style(row0.cell_li[2].attr), attr::UL_DOUBLE);
  let mut ansi_sgr = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut ansi_sgr);
  let sgr_str = String::from_utf8(ansi_sgr)?;
  assert!(sgr_str.contains("4:3"));
  assert!(sgr_str.contains("38;2;255;128;0"));
  assert!(sgr_str.contains("4:2"));
  // Re-parse emitted ANSI into a fresh screen to verify roundtrip fidelity.
  let mut replay_screen = prev.clone();
  let mut replay_parser = VtParser::new();
  let mut replay_reply = Vec::new();
  replay_parser.feed(sgr_str.as_bytes(), &mut replay_screen, &mut replay_reply);
  assert_eq!(replay_screen.row(0).cell_li, row0.cell_li);
  prev = cli.screen().clone();

  // 3. One-shot OSC 7 / OSC 52 write / OSC 112 passthrough deduplication (query, C1 0x9C, OSC 8 & OSC 133 dropped).
  host.push_pty_bytes(
    b"\x1b]7;file://host/dir\x07\x1b]7;file://host/\xc2\x9cevil\x07\x1b]8;;https://example.com\x07link\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07\x1b]133;A;click_events=1\x07\x1b]133;B\x07\x1b]112;\x07",
    t0 + Duration::from_millis(120),
  );
  for f in host.poll_frame_li(t0 + Duration::from_millis(140), 4096, true) {
    let _ = cli.on_wire_fragment(&f)?;
  }
  let mut ansi_osc = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut ansi_osc);
  let osc_str = String::from_utf8(ansi_osc)?;
  assert!(osc_str.contains("\x1b]7;file://host/dir\x07"));
  assert!(!osc_str.contains("evil"));
  assert!(!osc_str.contains("\x1b]8;"));
  assert!(osc_str.contains("\x1b]52;c;aGVsbG8=\x07"));
  assert!(!osc_str.contains("\x1b]52;c;?\x07"));
  assert!(!osc_str.contains("\x1b]133;"));
  assert!(osc_str.contains("\x1b]112;\x07"));
  prev = cli.screen().clone();
  // Next frame does NOT re-emit previously seen OSCs.
  host.push_pty_bytes(b"!", t0 + Duration::from_millis(150));
  for f in host.poll_frame_li(t0 + Duration::from_millis(170), 4096, true) {
    let _ = cli.on_wire_fragment(&f)?;
  }
  let mut ansi_no_dup = Vec::new();
  render_ansi(Some(&prev), cli.screen(), &mut ansi_no_dup);
  assert!(!String::from_utf8(ansi_no_dup)?.contains("52;c;aGVsbG8="));

  // 4. Parser features: REP (`CSI b`), CHT/CBT tabs (`I`/`Z`), DECSTR (`! p`), DECRQM,
  // Kitty keyboard, modifyOtherKeys, XTVERSION, XTWINOPS, FOCUS_EVENT, APP_KEYPAD, mouse fix.
  let mut parser = VtParser::new();
  let mut scr = Screen::new(20, 6);
  let mut out_rep = Vec::new();
  parser.feed(b"a\x1b[4b", &mut scr, &mut out_rep);
  assert_eq!(row_text(&scr, 0), "aaaaa");

  parser.feed(b"\x1b[I", &mut scr, &mut out_rep);
  assert_eq!(scr.cursor.col, 8);
  parser.feed(b"\x1b[Z", &mut scr, &mut out_rep);
  assert_eq!(scr.cursor.col, 0);

  let mut q_rep = Vec::new();
  parser.feed(
    b"\x1b[?2004h\x1b[?2026h\x1b[?2004$p\x1b[?2026$p\x1b[>5u\x1b[?u\x1b[>4;2m\x1b[?4m\x1b[>0q\x1b[18t",
    &mut scr,
    &mut q_rep,
  );
  let q_str = String::from_utf8(q_rep)?;
  assert!(q_str.contains("\x1b[?2004;1$y"));
  assert!(q_str.contains("\x1b[?2026;1$y"));
  assert!(q_str.contains("\x1b[?5u"));
  assert!(q_str.contains("\x1b[>4;2m"));
  assert!(q_str.contains(&format!("\x1bP>|bbb {}\x1b\\", env!("CARGO_PKG_VERSION"))));
  assert!(q_str.contains("\x1b[8;6;20t"));

  // Focus, keypad, mouse mode reset guard (`1002h` + `1000l` keeps `1002`).
  let mut m_rep = Vec::new();
  parser.feed(
    b"\x1b[?1004h\x1b=\x1b[?1002h\x1b[?1000l\x1b[?1006h",
    &mut scr,
    &mut m_rep,
  );
  assert!(scr.has_mode(term_mode::FOCUS_EVENT | term_mode::APP_KEYPAD | term_mode::SGR_MOUSE));
  assert_eq!(scr.mouse_mode, 1002);
  let mut mode_ansi = Vec::new();
  render_ansi(None, &scr, &mut mode_ansi);
  let mode_str = String::from_utf8(mode_ansi)?;
  assert!(mode_str.contains("\x1b[?1004h"));
  assert!(mode_str.contains("\x1b="));
  assert!(mode_str.contains("\x1b[?1002h"));
  assert!(mode_str.contains("\x1b[?1006h"));
  assert!(mode_str.contains("\x1b[=5;1u"));
  assert!(mode_str.contains("\x1b[>4;2m"));

  // DECSTR clears cursor_style & kbd flags without erasing screen text.
  parser.feed(b"\x1b[6 q\x1b[!p", &mut scr, &mut m_rep);
  assert_eq!(scr.cursor_style, 0);
  assert_eq!(scr.kbd_flags(), 0);
  assert_eq!(row_text(&scr, 0), "aaaaa");

  // 5. PredictionEngine consumes multi-byte CSI/mouse/Kitty/paste sequences cleanly.
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let base = Screen::new(40, 6);
  pred.on_user_bytes(b"\x1b[<0;10;5M\x1b[3~\x1b[1;5C\x1b[200~", &base, 1, t0);
  let mut pview = base.clone();
  pred.apply_overlay(&mut pview, None, t0);
  assert_eq!(row_text(&pview, 0), "");
  OK
}

#[test]
fn utf8_and_csi_fast_paths_match_bytewise_and_scroll_render() -> Result<()> {
  let payload = b"\x1b[1;38;2;10;200;50mHello \xe4\xb8\xad\xe6\x96\x87\xf0\x9f\x9a\x80!\x1b[0m\r\n\
\x1b[4:3;38:2::255:128:0mcolon-sgr\x1b[0m\x1b[6 q\x1b[?2004h\x1b[?2004$p\r\n\
\x1b[10;5Hpos\r\n\x1b[8;12;40t\x1b[6n";

  // Reference: 1 byte at a time (never triggers multi-byte batch fast paths).
  let mut p_byte = VtParser::new();
  let mut s_byte = Screen::new(40, 12);
  let mut r_byte = Vec::new();
  for &b in payload.iter() {
    p_byte.feed(&[b], &mut s_byte, &mut r_byte);
  }

  // Whole-slice batch fast paths + split-boundary UTF-8 / CSI feed.
  let mut p_fast = VtParser::new();
  let mut s_fast = Screen::new(40, 12);
  let mut r_fast = Vec::new();
  p_fast.feed(payload, &mut s_fast, &mut r_fast);

  assert_eq!(r_fast, r_byte);
  assert_eq!(s_fast.cursor, s_byte.cursor);
  assert_eq!(s_fast.cursor_style, s_byte.cursor_style);
  assert_eq!(s_fast.mode, s_byte.mode);
  for (a, b) in s_fast.active_row_iter().zip(s_byte.active_row_iter()) {
    assert_eq!(a.cell_li, b.cell_li);
    assert_eq!(a.wrapped, b.wrapped);
  }

  // Cross-chunk split inside multi-byte UTF-8 and CSI sequence.
  let split = b"Hi \xe4\xb8\xad\xe6\x96\x87\x1b[38;2;1;2;3mX";
  for cut in 1..split.len() {
    let mut p_split = VtParser::new();
    let mut s_split = Screen::new(20, 4);
    let mut r_split = Vec::new();
    p_split.feed(&split[..cut], &mut s_split, &mut r_split);
    p_split.feed(&split[cut..], &mut s_split, &mut r_split);
    assert_eq!(row_text(&s_split, 0), "Hi 中文X");
  }

  // Mosh-style scroll emission reduces wire bytes and replays identically on 80x24.
  let mut s1 = Screen::new(80, 24);
  let mut s2 = Screen::new(80, 24);
  let mut p1 = VtParser::new();
  let mut p2 = VtParser::new();
  let mut rep = Vec::new();
  for i in 0..30u32 {
    let line = format!("\x1b[38;2;90;180;250m[{i:04}]\x1b[0m log-line payload={i}\r\n");
    p1.feed(line.as_bytes(), &mut s1, &mut rep);
    p2.feed(line.as_bytes(), &mut s2, &mut rep);
  }
  for i in 30..34u32 {
    let line = format!("\x1b[38;2;90;180;250m[{i:04}]\x1b[0m log-line payload={i}\r\n");
    p2.feed(line.as_bytes(), &mut s2, &mut rep);
  }
  let mut ansi = Vec::new();
  render_ansi(Some(&s1), &s2, &mut ansi);
  assert!(
    ansi.len() < 512,
    "expected compact scroll ANSI, got {} bytes",
    ansi.len()
  );
  let mut replayed = s1.clone();
  let mut pr = VtParser::new();
  pr.feed(&ansi, &mut replayed, &mut rep);
  for (a, b) in replayed.active_row_iter().zip(s2.active_row_iter()) {
    assert_eq!(a.cell_li, b.cell_li);
  }
  assert_eq!(replayed.cursor.col, s2.cursor.col);
  assert_eq!(replayed.cursor.row, s2.cursor.row);
  OK
}

#[test]
fn ssp_client_drops_diff_when_base_missing_without_garble() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let mut cli = SspClient::new(40, 8);
  let t0 = Instant::now();

  // Frame 1: host draws "HEADER" and client receives it + ACKs nothing yet.
  host.push_pty_bytes(b"HEADER-LINE\r\n", t0);
  let f1_li = host.poll_frame_li(t0 + Duration::from_millis(20), 1024, false);
  assert!(!f1_li.is_empty());
  for f in &f1_li {
    assert!(cli.on_wire_fragment(f)?.is_some());
  }
  assert_eq!(row_text(cli.screen(), 0), "HEADER-LINE");

  // Frame 2 is LOST on the wire (client never sees new_num=2).
  let t1 = t0 + Duration::from_millis(30);
  host.push_pty_bytes(b"SECOND-LINE\r\n", t1);
  let _f2_lost = host.poll_frame_li(t1 + Duration::from_millis(20), 1024, false);

  // Frame 3 may be built optimistically against unacked Frame 2 (`old_num == 2`), which the client
  // must drop cleanly, or from the acked base thanks to prospective resend. Either way the visible
  // screen must never garble.
  let t2 = t1 + Duration::from_millis(25);
  host.push_pty_bytes(b"THIRD-LINE\r\n", t2);
  let f3_li = host.poll_frame_li(t2 + Duration::from_millis(20), 1024, false);
  for f in &f3_li {
    let _ = cli.on_wire_fragment(f)?;
  }
  assert_eq!(
    row_text(cli.screen(), 0),
    "HEADER-LINE",
    "a missing base must never garble the visible screen"
  );

  // Once ack timeout elapses (>40ms at default RTT), host falls back to acked/safe base and recovers.
  let t3 = t2 + Duration::from_millis(80);
  let f4_li = host.poll_frame_li(t3, 1024, false);
  assert!(!f4_li.is_empty());
  for f in &f4_li {
    let _ = cli.on_wire_fragment(f)?;
  }
  assert_eq!(row_text(cli.screen(), 0), "HEADER-LINE");
  assert_eq!(row_text(cli.screen(), 1), "SECOND-LINE");
  assert_eq!(row_text(cli.screen(), 2), "THIRD-LINE");

  // Also test `HostFrame` encoding with non-zero missing `old_num` directly.
  let mut diff_buf = vec![0u8; 512];
  let mut next = host.current_screen().clone();
  next.move_to(0, 3, false);
  next.put_utf8_run("FOURTH");
  let diff_len = {
    let mut dw = Writer::new(&mut diff_buf);
    encode_diff_into(Some(host.current_screen()), &next, &mut dw)?;
    dw.position()
  };
  let rogue = HostFrame {
    new_num: 99,
    old_num: 77,
    throwaway_num: 0,
    echo_ack: 0,
    exit_code: None,
    codec: FrameCodec::Raw,
    diff_payload: diff_buf[..diff_len].to_vec(),
  };
  let mut fbuf = vec![0u8; 1024];
  let flen = {
    let mut fw = Writer::new(&mut fbuf);
    rogue.encode(&mut fw)?;
    fw.position()
  };
  let mut pkt = Vec::with_capacity(12 + flen);
  pkt.extend_from_slice(&99u64.to_be_bytes());
  pkt.extend_from_slice(&0u16.to_be_bytes());
  pkt.extend_from_slice(&1u16.to_be_bytes());
  pkt.extend_from_slice(&fbuf[..flen]);
  assert!(cli.on_wire_fragment(&pkt)?.is_none());
  assert_eq!(row_text(cli.screen(), 3), "");
  OK
}

#[test]
fn vt_parser_trailing_semicolon_sgr_and_dcs_ignore_osc_esc() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(40, 6);
  let mut reply = Vec::new();

  // Trailing semicolon in `\x1b[1;m` must push default `0` reset after BOLD!
  parser.feed(b"\x1b[1;31mA\x1b[1;mB", &mut screen, &mut reply);
  let row0 = screen.row(0);
  assert_eq!(row0.cell_li[0].ch, 'A');
  assert_ne!(row0.cell_li[0].attr & attr::BOLD, 0);
  assert_eq!(screen.cell_style(0, 0).fg, Color::indexed(1).0);
  assert_eq!(row0.cell_li[1].ch, 'B');
  assert_eq!(row0.cell_li[1].attr, 0);
  assert_eq!(screen.cell_style(0, 1).fg, Color::DEFAULT.0);

  // DcsIgnore ending on BEL must clear `osc_esc` so a subsequent `\` in OscString works cleanly.
  let mut screen2 = Screen::new(40, 6);
  parser.feed(
    b"\x1bPignored\x1b\x07\x1b]2;Title\\Here\x07Z",
    &mut screen2,
    &mut reply,
  );
  assert_eq!(screen2.title, "Title\\Here");
  assert_eq!(row_text(&screen2, 0), "Z");
  OK
}

#[test]
fn predict_wide_char_backspace_and_password_box_original_contents() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(40, 4);
  let mut reply = Vec::new();
  let t0 = Instant::now();

  // 1. Wide-char backspace removes BOTH columns of CJK character.
  parser.feed("A中B".as_bytes(), &mut screen, &mut reply);
  let mut pred = PredictionEngine::new(PredictMode::Always);
  // Move back onto 'B' then backspace 'B' and backspace '中'.
  pred.on_user_bytes(b"\x7f\x7f", &screen, 1, t0);
  let mut view = screen.clone();
  pred.apply_overlay(&mut view, None, t0);
  assert_eq!(view.cursor.col, 1);
  assert_eq!(row_text(&view, 0), "A");

  // Also test typing a wide char locally then immediately backspacing it.
  let mut empty = Screen::new(40, 4);
  let mut pred2 = PredictionEngine::new(PredictMode::Always);
  pred2.on_user_bytes("中\x7f".as_bytes(), &empty, 1, t0);
  pred2.apply_overlay(&mut empty, None, t0);
  assert_eq!(empty.cursor.col, 0);
  assert_eq!(row_text(&empty, 0), "");

  // 2. Typing Space over already-blank cell in a password prompt does not false-confirm without cursor advance.
  let mut pw_screen = Screen::new(40, 4);
  parser.feed(b"Password: ", &mut pw_screen, &mut reply);
  let mut pred3 = PredictionEngine::new(PredictMode::Always);
  pred3.on_user_bytes(b"   ", &pw_screen, 10, t0);
  // Host ACKs echo_ack=10 while keeping cursor at col 10 (no echo).
  pred3.cull(&pw_screen, 10, t0 + Duration::from_millis(10));
  pred3.on_user_bytes(b"x", &pw_screen, 11, t0 + Duration::from_millis(20));
  let mut pw_view = pw_screen.clone();
  pred3.apply_overlay(&mut pw_view, None, t0 + Duration::from_millis(20));
  assert_eq!(
    row_text(&pw_view, 0),
    "Password:",
    "password no-echo mismatch must roll back and suppress tentative predictions"
  );
  OK
}

#[test]
fn scroll_histogram_up_down_decstbm_and_blank_screen_roundtrip() -> Result<()> {
  // 1. COW blank row sharing: Screen::new shares identical Rc<Row> across all blank rows.
  let s_blank = Screen::new(80, 30);
  assert!(Rc::ptr_eq(s_blank.row_rc(0), s_blank.row_rc(29)));
  let s_clone = s_blank.clone();
  assert!(Rc::ptr_eq(s_blank.row_rc(0), s_clone.row_rc(0)));

  // 2. Partial DECSTBM scrolling up and down preserves top header and bottom status bar.
  let mut parser = VtParser::new();
  let mut s1 = Screen::new(50, 12);
  let mut reply = Vec::new();
  parser.feed(
    b"\x1b[1;1H=== FIXED TOP HEADER ===\
      \x1b[12;1H=== FIXED STATUS BAR ===\
      \x1b[2;11r",
    &mut s1,
    &mut reply,
  );
  for idx in 1..=10u32 {
    let line = format!("\x1b[{};1Hbody-row-{idx:02}", idx + 1);
    parser.feed(line.as_bytes(), &mut s1, &mut reply);
  }

  // Scroll UP 2 lines inside DECSTBM [2..=11].
  let mut s_up = s1.clone();
  parser.feed(
    b"\x1b[2S\x1b[10;1Hnew-11\x1b[11;1Hnew-12",
    &mut s_up,
    &mut reply,
  );
  // The scroll hint travels as a wire op plus the matching DECSTBM in the renderer.
  let mut wire_up = Vec::new();
  encode_diff_to_vec(Some(&s1), &s_up, &mut wire_up)?;
  assert!(
    wire_up.len() < 200,
    "scroll diff should stay tiny: {}",
    wire_up.len()
  );

  let mut ansi_up = Vec::new();
  render_ansi(Some(&s1), &s_up, &mut ansi_up);
  assert!(String::from_utf8_lossy(&ansi_up).contains("\x1b[2;11r"));
  let mut replay_up = s1.clone();
  parser.feed(&ansi_up, &mut replay_up, &mut reply);
  for r in 0..12 {
    assert_eq!(replay_up.row(r).cell_li, s_up.row(r).cell_li);
  }

  // Streaming encode_diff_into -> decode_apply_diff roundtrip for scroll DOWN inside DECSTBM.
  let mut s_dn = s1.clone();
  parser.feed(
    b"\x1b[3T\x1b[2;1Htop-a\x1b[3;1Htop-b\x1b[4;1Htop-c",
    &mut s_dn,
    &mut reply,
  );
  let mut wire = vec![0u8; 4096];
  let n = {
    let mut w = Writer::new(&mut wire);
    encode_diff_into(Some(&s1), &s_dn, &mut w)?;
    w.position()
  };
  let mut applied_dn = s1.clone();
  let mut rd = Reader::new(&wire[..n]);
  decode_apply_diff(&mut applied_dn, &mut rd)?;
  assert!(rd.is_empty());
  for r in 0..12 {
    assert_eq!(applied_dn.row(r).cell_li, s_dn.row(r).cell_li);
  }
  assert_eq!(applied_dn.cursor.col, s_dn.cursor.col);
  assert_eq!(applied_dn.cursor.row, s_dn.cursor.row);

  // 3. Large mostly-blank screen O(R) check: 2 non-blank rows scrolled up by 1 out of 200 rows.
  let mut big1 = Screen::new(120, 200);
  big1.move_to(0, 5, false);
  big1.put_utf8_run("alpha");
  big1.move_to(0, 6, false);
  big1.put_utf8_run("beta");
  let mut big2 = big1.clone();
  big2.scroll_up_range(0, 199, 1);
  let mut big_wire = Vec::new();
  encode_diff_to_vec(Some(&big1), &big2, &mut big_wire)?;
  assert!(
    big_wire.len() < 32,
    "a one-line scroll on 200 rows must not resend rows: {} bytes",
    big_wire.len()
  );
  OK
}

/// Regression: clearing an attribute (e.g. tmux dropping underline on the rest of its status
/// line) used to emit a bare `ESC[m`. That is a *full* SGR reset, so every following cell lost
/// the gray foreground and background the renderer believed were still active.
#[test]
fn attribute_clear_keeps_color_state() -> Result<()> {
  let status =
    b"\x1b[38;5;240;40mprojectstar \x1b[4m0:fish*\x1b[24m 1:fish  2:fish\x1b[39m 2026-11-28";
  let mut src = Screen::new(100, 3);
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  parser.feed(status, &mut src, &mut reply);

  let mut ansi = Vec::new();
  render_ansi(None, &src, &mut ansi);
  assert!(
    !ansi.windows(3).any(|w| w == b"\x1b[m"),
    "renderer must not emit a parameterless SGR: {:?}",
    String::from_utf8_lossy(&ansi)
  );

  let mut replayed = Screen::new(100, 3);
  VtParser::new().feed(&ansi, &mut replayed, &mut reply);
  for (a, b) in replayed.active_row_iter().zip(src.active_row_iter()) {
    assert_eq!(a.cell_li, b.cell_li, "cell state diverged after replay");
  }
  OK
}

/// Modern fish enables Kitty keyboard flags (`ESC[=5u`) at every prompt. Those flags keep
/// sending literal text, so local echo prediction must stay on; only the "all keys as escape
/// codes" flag makes typed text unobservable.
#[test]
fn prediction_survives_kitty_keyboard_flags() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let mut base = Screen::new(40, 6);
  parser.feed(b"~\xe2\x9d\xaf \x1b[=5u", &mut base, &mut reply);
  assert_eq!(base.kbd_flags(), 5);

  let mut pred = PredictionEngine::new(PredictMode::Always);
  pred.update_srtt(Duration::from_micros(170));
  let now = Instant::now();
  pred.on_user_bytes(b"ls", &base, 1, now);
  assert!(
    pred.has_overlay(&base, None),
    "prediction must overlay with flags 5"
  );

  // "Report all keys as escape codes" hides the text, so prediction has to stand down.
  let mut esc = Screen::new(40, 6);
  parser.feed(b"\x1b[=8u", &mut esc, &mut reply);
  assert_eq!(esc.kbd_flags(), 8);
  let mut pred2 = PredictionEngine::new(PredictMode::Always);
  pred2.update_srtt(Duration::from_micros(170));
  pred2.on_user_bytes(b"ls", &esc, 1, now);
  assert!(
    !pred2.has_overlay(&esc, None),
    "escape-code keys cannot be predicted"
  );
  OK
}

/// Regression: a full last row leaves the real terminal in pending-wrap at the end of that row,
/// while the renderer used to believe the cursor had already moved to column 0 of the next row.
/// When the next row's first cells were unchanged and a later column changed, the emitted CUF
/// painted onto the wrong line.
#[test]
fn pending_wrap_second_row_repaint_is_not_offset() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let mut s1 = Screen::new(10, 3);
  parser.feed(b"012345678Xabcdefghij", &mut s1, &mut reply);
  let mut s2 = Screen::new(10, 3);
  parser.feed(b"012345678YabcdefghYj", &mut s2, &mut reply);
  assert_eq!(row_text(&s1, 0), "012345678X");
  assert_eq!(row_text(&s1, 1), "abcdefghij");
  assert_eq!(row_text(&s2, 0), "012345678Y");
  assert_eq!(row_text(&s2, 1), "abcdefghYj");

  // Rebuild the terminal state from the first frame, then apply only the diff.
  let mut out = Vec::new();
  render_ansi(None, &s1, &mut out);
  render_ansi(Some(&s1), &s2, &mut out);
  let mut replayed = Screen::new(10, 3);
  VtParser::new().feed(&out, &mut replayed, &mut reply);
  for r in 0..3 {
    assert_eq!(
      row_text(&replayed, r),
      row_text(&s2, r),
      "row {r} diverged after diff replay"
    );
  }
  OK
}

/// Two frames interleaved across paths must both reassemble: the old single-slot assembler threw
/// away every fragment collected for frame N as soon as any fragment of frame N+1 arrived.
#[test]
fn fragment_reassembly_keeps_interleaved_frame() -> Result<()> {
  let mut host = SspHost::new(80, 24);
  let mut cli = SspClient::new(80, 24);
  let t0 = Instant::now();
  let mut payload_li = Vec::new();
  for i in 0..3u32 {
    let mut text = Vec::new();
    let mut seed = 0x5eed_0001u32.wrapping_add(i);
    for _ in 0..40u32 {
      let mut line = String::new();
      for _ in 0..120u32 {
        // Deterministic pseudo-random letters keep the payload incompressible so each frame really
        // spans several datagrams at the small MTU used here.
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        line.push((b'a' + (seed >> 24) as u8 % 26) as char);
      }
      text.extend_from_slice(line.as_bytes());
      text.extend_from_slice(b"\r\n");
    }
    host.push_pty_bytes(&text, t0);
    // Forced sync bypasses the coalesce/pacing gates so each round emits exactly one frame.
    payload_li.extend(host.poll_frame_li(t0 + Duration::from_millis(10 * u64::from(i)), 120, true));
  }

  type FragmentsByFrame = Vec<(u64, Vec<Vec<u8>>)>;
  let mut by_frame: FragmentsByFrame = Vec::new();
  for pkt in &payload_li {
    let num = u64::from_be_bytes(pkt[..8].try_into().map_err(|_| Error::InvalidFrame)?);
    match by_frame.iter_mut().find(|(n, _)| *n == num) {
      Some((_, li)) => li.push(pkt.to_vec()),
      None => by_frame.push((num, vec![pkt.to_vec()])),
    }
  }
  assert!(by_frame.len() >= 2, "need at least two frames");
  let (_, f0) = by_frame[0].clone();
  let (n1, f1) = by_frame[1].clone();
  assert!(f0.len() >= 2, "frame 0 must be fragmented");
  assert!(f1.len() >= 2, "frame 1 must be fragmented");

  // Interleave: the tail of frame N+1 arrives before the fragments of frame N.
  assert!(cli.on_wire_fragment(&f1[1])?.is_none());
  for frag in &f0 {
    let _ = cli.on_wire_fragment(frag)?;
  }
  let mut got_n1 = None;
  for (idx, frag) in f1.iter().enumerate() {
    if idx == 1 {
      continue; // already delivered out of order above
    }
    if let Some(update) = cli.on_wire_fragment(frag)? {
      got_n1 = Some(update.frame_num);
    }
  }
  assert_eq!(got_n1, Some(n1), "frame N+1 must still reassemble");
  OK
}

/// A forged 12-byte header claiming a huge fragment count must be rejected without allocating.
#[test]
fn fragment_header_with_huge_count_is_rejected() -> Result<()> {
  let mut cli = SspClient::new(40, 8);
  let mut pkt = vec![0u8; 12 + 8];
  pkt[..8].copy_from_slice(&7u64.to_be_bytes());
  pkt[8..10].copy_from_slice(&0u16.to_be_bytes());
  pkt[10..12].copy_from_slice(&60_000u16.to_be_bytes());
  assert!(cli.on_wire_fragment(&pkt).is_err());
  OK
}

/// `DEC 2026` must hold the frame while the application is mid-redraw, but never longer than the
/// cap, and a resize has to mark the session dirty so it flushes without further output.
#[test]
fn sync_output_holds_frames_and_resize_marks_dirty() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let t0 = Instant::now();
  host.push_pty_bytes(b"\x1b[?2026hhello", t0);
  assert!(
    host
      .poll_frame_li(t0 + Duration::from_millis(30), 1024, false)
      .is_empty(),
    "frame must be held while synchronized output is open"
  );
  let released = host.poll_frame_li(t0 + Duration::from_millis(200), 1024, false);
  assert!(!released.is_empty(), "hold must expire after the cap");
  host.push_pty_bytes(b"\x1b[?2026l", t0 + Duration::from_millis(210));
  let after_close = host.poll_frame_li(t0 + Duration::from_millis(240), 1024, false);
  assert!(
    !after_close.is_empty(),
    "closing sync output flushes at once"
  );

  // A resize with no further PTY output must still produce a frame.
  let mut cli = SspClient::new(40, 8);
  let _ = cli.queue_resize(60, 20);
  let msg_bytes = cli
    .build_user_msg(false, t0 + Duration::from_millis(300))
    .expect("resize msg");
  let msg = UserMsg::decode(&mut Reader::new(&msg_bytes))?;
  let action_li = host.on_user_msg(&msg, t0 + Duration::from_millis(300));
  assert!(matches!(action_li[0], UserAction::Resize { .. }));
  assert!(
    !host
      .poll_frame_li(t0 + Duration::from_millis(330), 1024, false)
      .is_empty(),
    "resize must mark the session dirty"
  );
  OK
}

/// A predicted blank that matches an already-blank host cell must not credit an epoch: that is
/// exactly what a password prompt looks like, and crediting it made later characters echo locally.
#[test]
fn blank_prediction_does_not_confirm_epoch() -> Result<()> {
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let base = Screen::new(40, 6);
  let t0 = Instant::now();
  // Backspace over an empty prompt predicts a blank cell; the host cell is already blank.
  pred.on_user_bytes(b"\x7f", &base, 1, t0);
  pred.cull(&base, 1, t0 + Duration::from_millis(10));
  assert_eq!(
    pred.confirmed_epoch(),
    0,
    "unchanged blank cell must not confirm the epoch"
  );
  OK
}

/// Delete/Home/End (and the Kitty `CSI u` form) rewrite the line in ways local echo cannot model,
/// so the overlay must stop painting new characters until the host confirms.
#[test]
fn edit_keys_suspend_prediction_painting() -> Result<()> {
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let base = Screen::new(40, 6);
  let t0 = Instant::now();
  pred.on_user_bytes(b"ab", &base, 1, t0);
  let mut view = base.clone();
  pred.apply_overlay(&mut view, None, t0);
  assert_eq!(row_text(&view, 0), "ab");

  // Delete key: the following characters must not be painted on top of a line we no longer know.
  pred.on_user_bytes(b"\x1b[3~", &base, 2, t0);
  pred.on_user_bytes(b"c", &base, 3, t0);
  let mut view2 = base.clone();
  pred.apply_overlay(&mut view2, None, t0);
  assert!(
    !row_text(&view2, 0).contains('c'),
    "prediction must pause after an unmodelled edit key"
  );
  OK
}

/// Deleting, inserting or erasing through the middle of a wide glyph must not leave half of it
/// behind: a lone lead or continuation cell renders as a full-width glyph over its neighbour.
#[test]
fn wide_glyph_boundaries_never_leave_half_cells() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let mut screen = Screen::new(10, 3);
  // Row 0: a CJK glyph (width 2) at column 2, then cursor back onto its tail.
  parser.feed("ab中cd".as_bytes(), &mut screen, &mut reply);
  assert_eq!(row_text(&screen, 0), "ab中cd");

  // DCH at the continuation cell of the glyph: the lead must go too.
  parser.feed(b"\x1b[1;4H\x1b[1P", &mut screen, &mut reply);
  let row = screen.row(0);
  let orphan_lead = row.cell_li.iter().any(|c| c.width() == 2);
  let orphan_tail = row.cell_li.iter().any(|c| c.is_wide_cont());
  assert!(
    !orphan_lead || orphan_tail,
    "row kept a wide lead without its continuation: {row:?}"
  );
  assert!(
    !orphan_tail || orphan_lead,
    "row kept a continuation without its wide lead"
  );

  // Same for ICH and for an erase that starts inside the glyph.
  let mut screen2 = Screen::new(10, 3);
  parser.feed("ab中cd".as_bytes(), &mut screen2, &mut reply);
  parser.feed(b"\x1b[1;4H\x1b[1@", &mut screen2, &mut reply);
  let row2 = screen2.row(0);
  assert!(
    !row2.cell_li.iter().any(|c| c.is_wide_cont()) || row2.cell_li.iter().any(|c| c.width() == 2)
  );

  let mut screen3 = Screen::new(10, 3);
  parser.feed("ab中cd".as_bytes(), &mut screen3, &mut reply);
  parser.feed(b"\x1b[1;4H\x1b[1K", &mut screen3, &mut reply);
  let row3 = screen3.row(0);
  assert!(
    !row3.cell_li.iter().any(|c| c.width() == 2) || row3.cell_li.iter().any(|c| c.is_wide_cont())
  );

  // Narrowing the screen so the truncation lands inside the glyph.
  let mut screen4 = Screen::new(10, 3);
  parser.feed("ab中cd".as_bytes(), &mut screen4, &mut reply);
  // Truncating to three columns cuts the glyph's continuation cell off.
  screen4.resize(3, 3);
  let row4 = screen4.row(0);
  assert!(
    row4
      .cell_li
      .iter()
      .all(|c| c.width() != 2 && !c.is_wide_cont()),
    "resize kept half a wide glyph: {row4:?}"
  );
  assert_eq!(row_text(&screen4, 0), "ab");
  OK
}

/// A drag-resize fires SIGWINCH dozens of times; only the final size has to reach the host, and
/// collapsing must not punch a hole in the event sequence (the host derives `echo_ack` from it).
#[test]
fn resize_storm_collapses_to_latest_size() -> Result<()> {
  let mut cli = SspClient::new(80, 24);
  let mut host = SspHost::new(80, 24);
  let t0 = Instant::now();
  let _ = cli.queue_key(b"a");
  for (c, r) in [(81u16, 24u16), (90, 30), (100, 40), (120, 50)] {
    let _ = cli.queue_resize(c, r);
  }
  let last_seq = cli.queue_key(b"b");

  let msg_bytes = cli.build_user_msg(false, t0).expect("msg");
  let msg = UserMsg::decode(&mut Reader::new(&msg_bytes))?;
  let resize_cnt = msg
    .event_li
    .iter()
    .filter(|ev| matches!(ev, UserEvent::Resize { .. }))
    .count();
  assert_eq!(resize_cnt, 1, "only the latest resize should remain");
  assert!(msg.event_li.contains(&UserEvent::Resize {
    col_cnt: 120,
    row_cnt: 50
  }));

  // The host must see both keystrokes exactly once and acknowledge the whole contiguous batch.
  let action_li = host.on_user_msg(&msg, t0);
  let input_li: Vec<&UserAction> = action_li
    .iter()
    .filter(|a| matches!(a, UserAction::Input(_)))
    .collect();
  assert_eq!(
    input_li,
    vec![
      &UserAction::Input(b"a".to_vec()),
      &UserAction::Input(b"b".to_vec())
    ],
    "keystrokes must survive the resize collapse in order"
  );

  for pkt in host.poll_frame_li(t0 + Duration::from_millis(50), 1200, true) {
    let _ = cli.on_wire_fragment(&pkt)?;
  }
  assert_eq!(cli.echo_ack(), last_seq);
  assert!(!cli.needs_resend(t0 + Duration::from_secs(1), Duration::ZERO));

  let _ = cli.queue_key(b"c");
  let next_bytes = cli
    .build_user_msg(false, t0 + Duration::from_secs(1))
    .expect("msg");
  let next_msg = UserMsg::decode(&mut Reader::new(&next_bytes))?;
  let next_action_li = host.on_user_msg(&next_msg, t0 + Duration::from_secs(1));
  assert_eq!(next_action_li, vec![UserAction::Input(b"c".to_vec())]);
  OK
}

/// Typing at the cursor position must not pay a CUP before every character, and the frame must
/// still leave the replaying terminal byte-identical.
#[test]
fn incremental_frame_inherits_cursor_without_cup() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let mut s1 = Screen::new(40, 6);
  parser.feed(b"\xe2\x9d\xaf ", &mut s1, &mut reply);
  let mut s2 = s1.clone();
  parser.feed(b"a", &mut s2, &mut reply);

  let mut out = Vec::new();
  render_ansi(None, &s1, &mut out);
  render_ansi(Some(&s1), &s2, &mut out);
  let text = String::from_utf8_lossy(&out);
  assert!(
    !text.contains("[1;4H") && !text.contains("[1;1H"),
    "frame should continue from the inherited cursor: {text:?}"
  );

  let mut replayed = Screen::new(40, 6);
  VtParser::new().feed(&out, &mut replayed, &mut reply);
  for r in 0..6 {
    assert_eq!(row_text(&replayed, r), row_text(&s2, r), "row {r} diverged");
  }
  assert_eq!(replayed.cursor.col, s2.cursor.col);
  assert_eq!(replayed.cursor.row, s2.cursor.row);
  OK
}

/// A frame that ends right after a full, auto-wrapped row leaves the real terminal in pending-wrap;
/// the inherited position must not be trusted in that case.
#[test]
fn wrapped_row_frame_ends_with_exact_cursor() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let mut s1 = Screen::new(10, 4);
  parser.feed(b"0123456789", &mut s1, &mut reply);
  let mut s2 = s1.clone();
  parser.feed(b"X", &mut s2, &mut reply);

  let mut out = Vec::new();
  render_ansi(None, &s1, &mut out);
  render_ansi(Some(&s1), &s2, &mut out);
  let mut replayed = Screen::new(10, 4);
  VtParser::new().feed(&out, &mut replayed, &mut reply);
  assert_eq!(row_text(&replayed, 0), "0123456789");
  assert_eq!(row_text(&replayed, 1), "X");
  assert_eq!((replayed.cursor.row, replayed.cursor.col), (1, 1));
  OK
}

#[test]
fn scroll_recycles_rows_instead_of_cloning_blank_template() -> Result<()> {
  // Streaming output scrolls once per line. Installing another `Rc` handle on the shared blank
  // template makes the next write clone a full row (~3 KiB at 200 columns), which dominated parse
  // throughput, so the scroll paths take ownership of the rows they push out and reuse them.
  const ROWS: u16 = 4;
  // Keep the width-8 template cached: with a different width cached the template would be uniquely
  // owned, and a row that was never recycled would pass the refcount check below.
  let template = shared_blank_row(8);
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, ROWS);
  let mut reply = Vec::new();
  // Wrapped lines so the rows that later get recycled carry a wrap flag.
  parser.feed(
    b"0123456789abcdef\r\n0123456789abcdef\r\n",
    &mut screen,
    &mut reply,
  );
  assert!(
    screen.row(1).wrapped,
    "precondition: the wrapped flag is set"
  );
  for idx in 0..64u32 {
    parser.feed(format!("r{idx:02}\r\n").as_bytes(), &mut screen, &mut reply);
  }
  for row in 0..usize::from(ROWS) {
    assert_eq!(
      Rc::strong_count(screen.row_rc(row)),
      1,
      "row {row} must be owned by the buffer, not shared with the blank template"
    );
    assert!(
      !screen.row(row).wrapped,
      "recycled row {row} must not keep the previous wrap flag"
    );
  }
  // The trailing linefeed scrolled the last line up, leaving the cursor row blank.
  let visible = [
    row_text(&screen, 0),
    row_text(&screen, 1),
    row_text(&screen, 2),
    row_text(&screen, 3),
  ];
  assert_eq!(
    visible,
    ["r61", "r62", "r63", ""],
    "scrolled rows keep their content in order"
  );
  assert!(
    Rc::strong_count(&template) > 1,
    "precondition: the blank template is shared, so a shared blank row is detectable"
  );

  // Reverse index / insert-line scrolls the other way and must recycle as well.
  parser.feed(b"\x1b[H\x1b[L", &mut screen, &mut reply);
  for row in 0..usize::from(ROWS) {
    assert_eq!(
      Rc::strong_count(screen.row_rc(row)),
      1,
      "scroll-down row {row} must be owned by the buffer"
    );
  }
  assert_eq!(
    [
      row_text(&screen, 0),
      row_text(&screen, 1),
      row_text(&screen, 2),
      row_text(&screen, 3)
    ],
    ["", "r61", "r62", "r63"],
    "insert-line pushes the visible rows down"
  );
  OK
}

#[test]
fn cell_is_eight_bytes_and_styles_share_ids() -> Result<()> {
  assert_eq!(size_of::<Cell>(), 8);
  let mut parser = VtParser::new();
  let mut screen = Screen::new(12, 2);
  let mut reply = Vec::new();
  parser.feed(
    b"\x1b[38;5;9mA\x1b[58;5;3mB\x1b[0m\x1b[38;5;9mC\x1b[0mD",
    &mut screen,
    &mut reply,
  );
  let red = screen.cell_style(0, 0).fg;
  let ul = screen.cell_style(0, 1).ul;
  assert_eq!(red, Color::indexed(9).0);
  assert_eq!(ul, Color::indexed(3).0);
  assert_eq!(screen.cell_style(0, 2).fg, Color::indexed(9).0);
  assert_eq!(screen.cell_style(0, 3).fg, Color::DEFAULT.0);
  // The same rendition must intern to the same id, or the whole point of the table is lost.
  let row = screen.row(0);
  assert_eq!(row.cell_li[0].style_id, row.cell_li[2].style_id);
  assert!(
    row.extra.is_none(),
    "plain text must not allocate a cluster map"
  );

  // Underline colour survives render_ansi + reparse.
  let mut ansi = Vec::new();
  parser.feed(b"", &mut screen, &mut reply);
  let before = screen.clone();
  render_ansi(None, &before, &mut ansi);
  let mut replayed = Screen::new(12, 2);
  let mut p2 = VtParser::new();
  let mut reply2 = Vec::new();
  p2.feed(&ansi, &mut replayed, &mut reply2);
  assert_eq!(replayed.cell_style(0, 1).ul, ul);
  assert_eq!(replayed.cell_style(0, 0).fg, red);
  OK
}

#[test]
fn grapheme_clusters_survive_parse_wire_and_ansi() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(24, 3);
  let mut reply = Vec::new();
  let text = "e\u{0301}👨\u{200D}👩\u{200D}👧\u{200D}👦⚠\u{FE0F}🇨🇳x";
  parser.feed(text.as_bytes(), &mut screen, &mut reply);
  let row = screen.row(0);
  let heads: String = row
    .cell_li
    .iter()
    .filter(|c| !c.is_wide_cont())
    .map(|c| c.ch)
    .collect::<String>()
    .trim_end()
    .to_string();
  assert_eq!(heads, "e👨⚠🇨x");
  assert_eq!(row.gr_at(0), Some("\u{0301}"), "combining acute attaches");
  assert_eq!(
    row.gr_at(1),
    Some("\u{200D}👩\u{200D}👧\u{200D}👦"),
    "ZWJ family stays in one cell"
  );
  assert_eq!(row.gr_at(3), Some("\u{FE0F}"), "VS16 attaches");
  assert_eq!(row.cell_li[3].width(), 2, "VS16 upgrades the warning sign");
  assert_eq!(row.gr_at(5), Some("🇳"), "second flag half attaches");
  assert!(row.cell_li[0].has_grapheme());
  assert_eq!(row.cell_li[5].width(), 2, "flag base is two columns wide");
  assert_eq!(row.cell_li[7].ch, 'x');
  assert!(!row.cell_li[7].has_grapheme());

  // Wire: encode/decode must rebuild the same clusters.
  let mut wire = Vec::new();
  encode_diff_to_vec(None, &screen, &mut wire)?;
  let mut applied = Screen::new(24, 3);
  decode_apply_diff(&mut applied, &mut Reader::new(&wire))?;
  let decoded = applied.row(0);
  assert_eq!(decoded.gr_at(0), row.gr_at(0));
  assert_eq!(decoded.gr_at(1), row.gr_at(1));
  assert_eq!(decoded.gr_at(3), row.gr_at(3));
  assert_eq!(decoded.gr_at(5), row.gr_at(5));
  assert_eq!(decoded.cell_li[3].width(), 2);

  // ANSI: render + reparse keeps the clusters and the emoji width.
  let mut ansi = Vec::new();
  render_ansi(None, &screen, &mut ansi);
  let mut replayed = Screen::new(24, 3);
  let mut p2 = VtParser::new();
  p2.feed(&ansi, &mut replayed, &mut reply);
  let r2 = replayed.row(0);
  assert_eq!(r2.gr_at(0), Some("\u{0301}"));
  assert_eq!(r2.gr_at(1), Some("\u{200D}👩\u{200D}👧\u{200D}👦"));
  assert_eq!(r2.cell_li[3].width(), 2);
  OK
}

#[test]
fn grapheme_cluster_cap_bounds_hostile_input() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, 2);
  let mut reply = Vec::new();
  let mut hostile = String::from("a");
  for _ in 0..64 {
    hostile.push('\u{0301}');
  }
  parser.feed(hostile.as_bytes(), &mut screen, &mut reply);
  let gr = screen.row(0).gr_at(0).unwrap_or("");
  assert_eq!(
    gr.chars().count(),
    15,
    "cluster cap keeps 16 scalars incl. base"
  );
  OK
}

#[test]
fn vt500_decspecial_irm_tabs_and_queries() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(20, 4);
  let mut reply = Vec::new();

  // DEC Special Graphics: `ESC ( 0` makes GL draw the line-drawing set, `ESC ( B` restores ASCII.
  parser.feed(b"\x1b(0lqk\x1b(Bq", &mut screen, &mut reply);
  assert_eq!(row_text(&screen, 0), "┌─┐q");

  // G1 graphics designated with `ESC ) 0`, invoked with SO and dropped by SI.
  let mut s2 = Screen::new(20, 2);
  parser.feed(b"\x1b)0\x0eq\x0fq", &mut s2, &mut reply);
  assert_eq!(row_text(&s2, 0), "─q");

  // IRM: inserting at column 1 shifts the tail right instead of overwriting it.
  let mut ir = Screen::new(10, 2);
  parser.feed(b"abc\x1b[1;2H\x1b[4hX\x1b[4l", &mut ir, &mut reply);
  assert_eq!(row_text(&ir, 0), "aXbc");
  assert!(!ir.has_mode(term_mode::INSERT));

  // Tab stops: default is every 8 columns, HTS adds one, TBC 0 removes it, TBC 3 clears all.
  let mut tab = Screen::new(24, 2);
  parser.feed(b"\tX", &mut tab, &mut reply);
  assert_eq!(tab.row(0).cell_li[8].ch, 'X');
  parser.feed(b"\x1b[1;3H\x1bH\r\tY", &mut tab, &mut reply);
  assert_eq!(tab.row(0).cell_li[2].ch, 'Y', "custom stop at column 2");
  parser.feed(b"\x1b[1;3H\x1b[0g\r\tZ", &mut tab, &mut reply);
  assert_eq!(tab.row(0).cell_li[8].ch, 'Z', "stop cleared, next is 8");
  parser.feed(b"\x1b[3g\r\t\x1b[K", &mut tab, &mut reply);
  assert_eq!(tab.cursor.col, 23, "no stops left parks on the last column");

  // XTVERSION carries the crate version.
  let mut ver = Vec::new();
  parser.feed(b"\x1b[>0q", &mut screen, &mut ver);
  let ver = String::from_utf8(ver)?;
  assert!(ver.contains(env!("CARGO_PKG_VERSION")), "{ver}");

  // OSC 10/11 default colour queries.
  let mut col = Vec::new();
  parser.feed(b"\x1b]10;?\x07\x1b]11;?\x1b\\", &mut screen, &mut col);
  assert!(col.windows(3).any(|w| w == b"10;"));
  assert!(col.windows(3).any(|w| w == b"11;"));

  // DECSCNM / ?1007 / ?1048 are accepted and reported by DECRQM.
  let mut m = Screen::new(10, 2);
  parser.feed(
    b"\x1b[?5h\x1b[?1007h\x1b[1;3H\x1b[?1048h",
    &mut m,
    &mut reply,
  );
  assert!(m.has_mode(term_mode::REVERSE_VIDEO));
  assert!(m.has_mode(term_mode::ALT_SCROLL));
  parser.feed(b"\x1b[1;1H\x1b[?1048l", &mut m, &mut reply);
  assert_eq!(m.cursor.col, 2, "1048l restores the saved cursor");
  let mut rq = Vec::new();
  parser.feed(b"\x1b[?5$p\x1b[?1007$p\x1b[4$p", &mut m, &mut rq);
  let rq = String::from_utf8(rq)?;
  assert!(rq.contains("\x1b[?5;1$y"), "{rq}");
  assert!(rq.contains("\x1b[?1007;1$y"), "{rq}");
  assert!(rq.contains("\x1b[4;2$y"), "{rq}");
  OK
}

#[test]
fn cursor_movement_clamps_to_scroll_region_without_origin() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(10, 8);
  let mut reply = Vec::new();

  // DECSTBM rows 3..=5 (1-based) with DECOM reset: the region still traps the cursor.
  parser.feed(b"\x1b[3;5r", &mut screen, &mut reply);
  assert!(!screen.has_mode(term_mode::ORIGIN));

  parser.feed(b"\x1b[4;1H\x1b[99A", &mut screen, &mut reply);
  assert_eq!(screen.cursor.row, 2, "CUU stops at the top margin");
  parser.feed(b"\x1b[99B", &mut screen, &mut reply);
  assert_eq!(screen.cursor.row, 4, "CUD stops at the bottom margin");

  parser.feed(b"\x1b[4;5H\x1b[99F", &mut screen, &mut reply);
  assert_eq!((screen.cursor.row, screen.cursor.col), (2, 0));
  parser.feed(b"\x1b[4;5H\x1b[99E", &mut screen, &mut reply);
  assert_eq!((screen.cursor.row, screen.cursor.col), (4, 0));

  // Outside the region the movement still reaches the screen edges.
  parser.feed(b"\x1b[1;1H\x1b[99A", &mut screen, &mut reply);
  assert_eq!(screen.cursor.row, 0);
  parser.feed(b"\x1b[8;1H\x1b[99B", &mut screen, &mut reply);
  assert_eq!(screen.cursor.row, 7);

  // Origin mode keeps its relative clamping on top of the margins.
  parser.feed(b"\x1b[?6h\x1b[1;1H\x1b[99B", &mut screen, &mut reply);
  assert_eq!(screen.cursor.row, 4);
  OK
}

#[test]
fn cht_cbt_walk_custom_tab_stops() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(40, 2);
  let mut reply = Vec::new();

  // Default stops every 8 columns: CHT 2 lands on 16, CBT 1 returns to 8.
  parser.feed(b"\x1b[2I", &mut screen, &mut reply);
  assert_eq!(screen.cursor.col, 16);
  parser.feed(b"\x1b[Z", &mut screen, &mut reply);
  assert_eq!(screen.cursor.col, 8);

  // HTS adds a stop at column 10, which TAB and CHT both honour.
  parser.feed(b"\x1b[1;11H\x1bH\x1b[1;1H\t\t", &mut screen, &mut reply);
  assert_eq!(screen.cursor.col, 10);
  parser.feed(b"\x1b[1;1H\x1b[2I", &mut screen, &mut reply);
  assert_eq!(screen.cursor.col, 10);

  // TBC 0 drops the custom stop again: CHT 2 is back on column 16.
  parser.feed(
    b"\x1b[1;11H\x1b[0g\x1b[1;1H\x1b[2I",
    &mut screen,
    &mut reply,
  );
  assert_eq!(screen.cursor.col, 16);

  // CHT parks on the last column, CBT never crosses column 0.
  parser.feed(b"\x1b[1;30H\x1b[99I", &mut screen, &mut reply);
  assert_eq!(screen.cursor.col, 39);
  parser.feed(b"\x1b[1;5H\x1b[99Z", &mut screen, &mut reply);
  assert_eq!(screen.cursor.col, 0);
  OK
}

#[test]
fn render_syncs_reverse_video_alt_scroll_and_decrqm_1048() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, 2);
  let mut reply = Vec::new();
  parser.feed(b"\x1b[?5h\x1b[?1007h", &mut screen, &mut reply);

  let mut ansi = Vec::new();
  render_ansi(None, &screen, &mut ansi);
  assert!(
    ansi.windows(5).any(|w| w == b"\x1b[?5h"),
    "full redraw must enable DECSCNM: {}",
    String::from_utf8_lossy(&ansi)
  );
  assert!(
    ansi.windows(8).any(|w| w == b"\x1b[?1007h"),
    "full redraw must enable alternate scroll: {}",
    String::from_utf8_lossy(&ansi)
  );

  // Incremental frame turns both modes back off on the outer terminal.
  let prev = screen.clone();
  parser.feed(b"\x1b[?5l\x1b[?1007l", &mut screen, &mut reply);
  ansi.clear();
  render_ansi(Some(&prev), &screen, &mut ansi);
  assert!(
    ansi.windows(5).any(|w| w == b"\x1b[?5l"),
    "mode reset must reach the outer terminal: {}",
    String::from_utf8_lossy(&ansi)
  );
  assert!(ansi.windows(8).any(|w| w == b"\x1b[?1007l"));

  // DECRQM reports the non-persistent cursor-save mode as recognised.
  reply.clear();
  parser.feed(b"\x1b[?1048$p", &mut screen, &mut reply);
  assert_eq!(String::from_utf8(reply)?, "\x1b[?1048;1$y");
  OK
}

#[test]
fn osc_color_queries_and_xtversion_replies_are_exact() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, 2);
  let mut reply = Vec::new();

  // Both BEL- and ST-terminated queries answer with ST, default fg white and bg black.
  parser.feed(b"\x1b]10;?\x07\x1b]11;?\x1b\\", &mut screen, &mut reply);
  assert_eq!(
    String::from_utf8(reply)?,
    "\x1b]10;rgb:ffff/ffff/ffff\x1b\\\x1b]11;rgb:0000/0000/0000\x1b\\"
  );

  // XTVERSION names the crate together with the build version.
  let mut ver = Vec::new();
  parser.feed(b"\x1b[>0q", &mut screen, &mut ver);
  assert_eq!(
    String::from_utf8(ver)?,
    format!("\x1bP>|bbb {}\x1b\\", env!("CARGO_PKG_VERSION"))
  );
  OK
}

#[test]
fn render_uses_rep_for_long_runs_and_replays_exactly() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(40, 2);
  let mut reply = Vec::new();
  let line = format!("\x1b[1;31m{}\x1b[0m", "=".repeat(30));
  parser.feed(line.as_bytes(), &mut screen, &mut reply);
  let mut ansi = Vec::new();
  render_ansi(None, &screen, &mut ansi);
  let text = String::from_utf8(ansi.clone())?;
  assert!(
    text.contains("\x1b[29b"),
    "expected a REP run, got {text:?}"
  );
  let mut replayed = Screen::new(40, 2);
  let mut p2 = VtParser::new();
  p2.feed(&ansi, &mut replayed, &mut reply);
  assert_eq!(replayed.row(0).cell_li, screen.row(0).cell_li);
  assert_eq!(replayed.cell_style(0, 0).fg, Color::indexed(1).0);
  OK
}

#[test]
fn prospective_resend_recovers_after_a_lost_frame() -> Result<()> {
  let t0 = Instant::now();
  let mut host = SspHost::new(20, 3);
  let mut cli = SspClient::new(20, 3);

  host.push_pty_bytes(b"A", t0);
  let mut acked = 0;
  for f in host.poll_frame_li(t0, 1024, true) {
    if let Some(upd) = cli.on_wire_fragment(&f)? {
      acked = upd.frame_num;
    }
  }
  assert_eq!(row_text(cli.screen(), 0), "A");
  host.on_user_msg(
    &UserMsg {
      base_seq: 0,
      ack_host_num: acked,
      event_li: Vec::new(),
    },
    t0 + Duration::from_millis(1),
  );

  // Frame 2 is emitted but lost in transit.
  host.push_pty_bytes(b"B", t0 + Duration::from_millis(2));
  let _lost = host.poll_frame_li(t0 + Duration::from_millis(3), 1024, true);

  // Frame 3 is diffed from the acked base (frame 1) because that difference is tiny, so the client
  // can apply it even though it never saw frame 2.
  host.push_pty_bytes(b"C", t0 + Duration::from_millis(4));
  for f in host.poll_frame_li(t0 + Duration::from_millis(5), 1024, true) {
    let _ = cli.on_wire_fragment(&f)?;
  }
  assert_eq!(row_text(cli.screen(), 0), "ABC");
  OK
}

/// Regression: a wide glyph that does not fit in the last column wraps before being stored, and a
/// real terminal leaves the last column untouched. Clearing only the column used to orphan the
/// lead half of an existing wide pair, which later rendered as a half-width smear (screen
/// residue); clearing the whole column also dropped legitimate content ("abcdefghij" -> 9 chars).
#[test]
fn wide_wrap_at_last_column_keeps_previous_content() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();

  // A wide pair occupies cols 8..=9 of the bottom row; writing another wide glyph at col 9 must
  // scroll the intact pair up and put the new glyph on the fresh bottom row.
  let mut screen = Screen::new(10, 2);
  parser.feed(
    "\x1b[2;1Habcdefgh中\x1b[2;10H文".as_bytes(),
    &mut screen,
    &mut reply,
  );
  assert_eq!(row_text(&screen, 0), "abcdefgh中");
  assert!(screen.row(0).cell_li[8].is_wide());
  assert!(screen.row(0).cell_li[9].is_wide_cont());
  assert_eq!(row_text(&screen, 1), "文");

  // A normal glyph in the last column also survives the failed wide write.
  let mut screen = Screen::new(10, 3);
  parser.feed("abcdefghij\x1b[1;10H文".as_bytes(), &mut screen, &mut reply);
  assert_eq!(row_text(&screen, 0), "abcdefghij");
  assert_eq!(row_text(&screen, 1), "文");
  OK
}

/// Regression: scrolling a DECSTBM region anchored at row 0 by at least its own height
/// underflowed `bottom - shift` (a debug panic, and a huge copy range in release).
#[test]
fn scroll_up_region_anchored_at_top_full_shift() -> Result<()> {
  let mut screen = Screen::new(4, 4);
  for (r, ch) in ['a', 'b', 'c', 'd'].into_iter().enumerate() {
    screen.row_mut(r).set_cell(0, Cell::new(ch, 0, 0));
  }
  screen.scroll_up_range(0, 1, 2);
  assert!(screen.row(0).cell_li.iter().all(|c| c.is_blank()));
  assert!(screen.row(1).cell_li.iter().all(|c| c.is_blank()));
  assert_eq!(row_text(&screen, 2), "c");
  assert_eq!(row_text(&screen, 3), "d");
  OK
}

#[test]
fn clear_after_repeated_prompts_keeps_cursor_and_content() -> Result<()> {
  const COLS: u16 = 80;
  const ROWS: u16 = 24;
  let put = |scr: &mut Screen, r: usize, text: &str| {
    for (c, ch) in text.chars().enumerate() {
      scr.row_mut(r).set_cell(c, Cell::new(ch, 0, 0));
    }
  };
  let mut prev = Screen::new(COLS, ROWS);
  for r in 0..22 {
    if r % 2 == 0 {
      put(&mut prev, r, "❯");
    } else {
      put(
        &mut prev,
        r,
        "~ ❮                                                       root@c-us-01 13:06",
      );
    }
  }
  prev.cursor.row = 21;
  prev.cursor.col = 4;

  let mut next = Screen::new(COLS, ROWS);
  put(
    &mut next,
    0,
    "~ ❮                                                       root@c-us-01 13:06",
  );
  put(&mut next, 1, "❯");
  next.cursor.row = 1;
  next.cursor.col = 4;

  let mut ansi = Vec::new();
  render_ansi(None, &prev, &mut ansi);
  render_ansi(Some(&prev), &next, &mut ansi);
  let mut replayed = Screen::new(COLS, ROWS);
  VtParser::new().feed(&ansi, &mut replayed, &mut Vec::new());
  assert_eq!(row_text(&replayed, 0), row_text(&next, 0));
  assert_eq!(row_text(&replayed, 1), row_text(&next, 1));
  for r in 2..usize::from(ROWS) {
    assert_eq!(row_text(&replayed, r), "", "row {r} must be cleared");
  }
  assert_eq!(replayed.cursor.row, next.cursor.row);
  assert_eq!(replayed.cursor.col, next.cursor.col);
  OK
}

/// The SSP diff is a second, independent encoding of "prev -> next" (scroll hints + row
/// patches, without `render_ansi`'s terminal sequences). A clear can look deceptively like a
/// scroll; the decoder must reconstruct every cell exactly, not just the visible prompt.
#[test]
fn ssp_diff_roundtrip_after_clear() -> Result<()> {
  const COLS: u16 = 80;
  const ROWS: u16 = 24;
  let put = |scr: &mut Screen, r: usize, text: &str| {
    for (c, ch) in text.chars().enumerate() {
      scr.row_mut(r).set_cell(c, Cell::new(ch, 0, 0));
    }
  };
  let mut prev = Screen::new(COLS, ROWS);
  for r in 0..22 {
    if r % 2 == 0 {
      put(&mut prev, r, "❯");
    } else {
      put(
        &mut prev,
        r,
        "~ ❮                                                       root@c-us-01 13:06",
      );
    }
  }
  prev.cursor.row = 21;
  prev.cursor.col = 4;

  let mut next = Screen::new(COLS, ROWS);
  put(
    &mut next,
    0,
    "~ ❮                                                       root@c-us-01 13:06",
  );
  put(&mut next, 1, "❯");
  next.cursor.row = 1;
  next.cursor.col = 4;

  let mut diff = Vec::new();
  encode_diff_to_vec(Some(&prev), &next, &mut diff)?;
  let mut got = prev.clone();
  let mut reader = Reader::new(&diff);
  decode_apply_diff(&mut got, &mut reader)?;
  for r in 0..usize::from(ROWS) {
    assert_eq!(row_text(&got, r), row_text(&next, r), "row {r}");
  }
  assert_eq!(got.cursor.row, next.cursor.row);
  assert_eq!(got.cursor.col, next.cursor.col);
  OK
}

/// Randomized roundtrip over the SSP diff encoder/decoder: every `prev -> next` transition the
/// client can receive must reconstruct `next` exactly, including scroll hints and partial rows.
#[test]
fn ssp_diff_roundtrip_fuzz() -> Result<()> {
  const ROW_TEXTS: [&str; 7] = [
    "~ ❮ root@c-us-01 13:06",
    "❯",
    "",
    "❯ clear",
    "~ ❮",
    "abc",
    "❯   %",
  ];
  let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
  let mut rnd = || {
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    seed
  };
  let put = |scr: &mut Screen, r: usize, text: &str| {
    for (c, ch) in text.chars().enumerate() {
      if c < usize::from(scr.cols) {
        scr.row_mut(r).set_cell(c, Cell::new(ch, 0, 0));
      }
    }
  };
  let blank_row = |scr: &mut Screen, r: usize| {
    for c in 0..usize::from(scr.cols) {
      scr.row_mut(r).set_cell(c, Cell::new(' ', 0, 0));
    }
  };

  for case in 0..5000u32 {
    let rows = 3 + (rnd() % 28) as u16;
    let cols = 20 + (rnd() % 60) as u16;
    let mut prev = Screen::new(cols, rows);
    for r in 0..usize::from(rows) {
      put(&mut prev, r, ROW_TEXTS[(rnd() % 7) as usize]);
    }
    prev.cursor.row = (rnd() % u64::from(rows)) as u16;
    prev.cursor.col = (rnd() % u64::from(cols)) as u16;

    let mut next = prev.clone();
    match rnd() % 6 {
      0 => {
        for r in 0..usize::from(rows) {
          blank_row(&mut next, r);
        }
        put(&mut next, 0, ROW_TEXTS[(rnd() % 7) as usize]);
      }
      1 => next.scroll_up_range(0, rows - 1, 1 + (rnd() % 2) as u16),
      2 => next.scroll_down_range(0, rows - 1, 1 + (rnd() % 2) as u16),
      3 => {
        let r = (rnd() % u64::from(rows)) as usize;
        blank_row(&mut next, r);
        put(&mut next, r, ROW_TEXTS[(rnd() % 7) as usize]);
      }
      4 => {
        let r = (rnd() % u64::from(rows)) as usize;
        let c = (rnd() % u64::from(cols)) as usize;
        next.row_mut(r).set_cell(c, Cell::new('Z', 0, 0));
      }
      _ => {
        let r = (rnd() % u64::from(rows)) as usize;
        let c = (rnd() % u64::from(cols)) as usize;
        next.row_mut(r).set_cell(c, Cell::BLANK);
      }
    }
    next.cursor.row = (rnd() % u64::from(rows)) as u16;
    next.cursor.col = (rnd() % u64::from(cols)) as u16;

    let mut diff = Vec::new();
    encode_diff_to_vec(Some(&prev), &next, &mut diff)?;
    let mut got = prev.clone();
    let mut reader = Reader::new(&diff);
    decode_apply_diff(&mut got, &mut reader)?;
    for r in 0..usize::from(rows) {
      assert_eq!(
        got.row(r).cell_li,
        next.row(r).cell_li,
        "case {case} row {r} ({cols}x{rows})"
      );
    }
    assert_eq!(
      (got.cursor.row, got.cursor.col),
      (next.cursor.row, next.cursor.col),
      "case {case} cursor ({cols}x{rows})"
    );
  }
  OK
}

/// A large `clear` (Tide transient prompts make the pre-clear screen dense) must reconstruct
/// the exact host screen through the SSP frame path, including compression.
#[test]
fn ssp_dense_clear_frame_applies_exactly() -> Result<()> {
  let mut host = SspHost::new(172, 50);
  let mut cli = SspClient::new(172, 50);
  let mut t = Instant::now();

  let ack = |cli: &mut SspClient, host: &mut SspHost, t: Instant| -> Result<()> {
    if let Some(bytes) = cli.build_user_msg(true, t) {
      let mut r = Reader::new(&bytes);
      let msg = UserMsg::decode(&mut r)?;
      let _ = host.on_user_msg(&msg, t);
    }
    OK
  };

  // Dense pre-clear screen: alternating Tide transient prompts and full prompts.
  let mut pre = String::new();
  for r in 0..44 {
    if r % 2 == 0 {
      pre.push_str("❯\r\n");
    } else {
      pre.push_str("~ ❮ root@c-us-01 16:00\r\n");
    }
  }
  host.push_pty_bytes(pre.as_bytes(), t);
  for frag in host.poll_frame_li(t + Duration::from_millis(10), 40, true) {
    cli.on_wire_fragment(&frag)?;
  }
  ack(&mut cli, &mut host, t + Duration::from_millis(10))?;

  // Clear, then a new prompt.
  t += Duration::from_millis(50);
  host.push_pty_bytes("\x1b[H\x1b[2J\x1b[3J~ ❮ root@c-us-01 16:05".as_bytes(), t);
  let clear_frames = host.poll_frame_li(t + Duration::from_millis(10), 40, true);
  for frag in &clear_frames {
    let _ = cli.on_wire_fragment(frag)?;
  }
  for r in 0..usize::from(host.current_screen().rows) {
    assert_eq!(
      row_text(cli.screen(), r),
      row_text(host.current_screen(), r),
      "row {r}"
    );
  }
  assert_eq!(cli.screen().cursor.row, host.current_screen().cursor.row);
  assert_eq!(cli.screen().cursor.col, host.current_screen().cursor.col);
  OK
}

/// The slow-input repro leaves the last pre-clear prompt at row 6 while the new prompt is at
/// row 0. Exercise the exact `prev -> next` transition through the SSP diff codec.
#[test]
fn ssp_diff_roundtrip_slow_clear_residue() -> Result<()> {
  const COLS: u16 = 172;
  const ROWS: u16 = 50;
  let put = |scr: &mut Screen, r: usize, text: &str| {
    for (c, ch) in text.chars().enumerate() {
      if c < usize::from(COLS) {
        scr.row_mut(r).set_cell(c, Cell::new(ch, 0, 0));
      }
    }
  };
  let mut prev = Screen::new(COLS, ROWS);
  put(
    &mut prev,
    0,
    "Last login: Sat Nov 28 16:05:00 2026 from 100.65.0.2",
  );
  put(&mut prev, 1, "欢迎来到 fish，友好交互的 shell");
  put(&mut prev, 2, "输入 help 获取 fish 的使用说明");
  put(&mut prev, 3, "❯");
  put(&mut prev, 4, "~ ❮                  root@c-us-01 16:05");
  put(&mut prev, 5, "❯");
  put(&mut prev, 6, "~ ❮                  root@c-us-01 16:05");
  prev.cursor.row = 6;
  prev.cursor.col = 4;

  let mut next = Screen::new(COLS, ROWS);
  put(&mut next, 0, "~ ❮                  root@c-us-01 16:06");
  next.cursor.row = 0;
  next.cursor.col = 4;

  let mut diff = Vec::new();
  encode_diff_to_vec(Some(&prev), &next, &mut diff)?;
  let mut got = prev.clone();
  let mut reader = Reader::new(&diff);
  decode_apply_diff(&mut got, &mut reader)?;
  for r in 0..usize::from(ROWS) {
    assert_eq!(row_text(&got, r), row_text(&next, r), "row {r}");
  }
  assert_eq!(got.cursor.row, next.cursor.row);
  assert_eq!(got.cursor.col, next.cursor.col);
  OK
}

/// PTY reads split escape sequences at arbitrary byte boundaries. A `clear` must erase the
/// whole screen no matter where the feed boundary falls.
#[test]
fn vt_parser_clear_split_across_feeds() -> Result<()> {
  const COLS: u16 = 80;
  const ROWS: u16 = 24;
  let put = |scr: &mut Screen, r: usize, text: &str| {
    for (c, ch) in text.chars().enumerate() {
      scr.row_mut(r).set_cell(c, Cell::new(ch, 0, 0));
    }
  };
  let base = {
    let mut scr = Screen::new(COLS, ROWS);
    for r in 0..usize::from(ROWS) {
      put(&mut scr, r, "~ ❮ old prompt");
    }
    scr
  };
  let data = "\x1b[H\x1b[2J\x1b[3J~ ❮ new prompt".as_bytes();
  let expected_tail = |scr: &Screen| {
    for r in 1..usize::from(ROWS) {
      assert_eq!(row_text(scr, r), "", "split, row {r}");
    }
    assert_eq!(row_text(scr, 0), "~ ❮ new prompt");
    assert_eq!((scr.cursor.row, scr.cursor.col), (0, 14));
  };
  for split in 0..=data.len() {
    let mut scr = base.clone();
    let mut parser = VtParser::new();
    let mut reply = Vec::new();
    parser.feed(&data[..split], &mut scr, &mut reply);
    parser.feed(&data[split..], &mut scr, &mut reply);
    expected_tail(&scr);

    // Also feed byte-by-byte, the worst-case boundary pattern.
    let mut scr = base.clone();
    let mut parser = VtParser::new();
    for b in data {
      parser.feed(from_ref(b), &mut scr, &mut reply);
    }
    expected_tail(&scr);
  }
  OK
}

#[test]
fn render_ansi_roundtrip_fuzz_with_full_width_prompts() -> Result<()> {
  const ROW_TEXT_LI: [&str; 8] = [
    "~ ❮                                                                     root@c-us-01 16:45",
    "~ ❮                                                                     root@c-us-01 16:44",
    "❯",
    "",
    "❯ clear",
    "~ ❮",
    "abc中文def",
    "012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789",
  ];
  let mut seed = 0x1234_5678_9abc_def0_u64;
  let mut rnd = || {
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    seed
  };

  for case in 0..5000u32 {
    let rows = 3 + (rnd() % 24) as u16;
    let cols = 20 + (rnd() % 75) as u16;
    let mut prev = Screen::new(cols, rows);
    let mut p = VtParser::new();
    let mut rep = Vec::new();
    for r in 0..usize::from(rows) {
      let txt = ROW_TEXT_LI[(rnd() % 8) as usize];
      prev.move_to(0, r as u16, false);
      p.feed(txt.as_bytes(), &mut prev, &mut rep);
      prev.row_mut(r).wrapped = (rnd() % 5) == 0;
    }
    prev.cursor.row = (rnd() % u64::from(rows)) as u16;
    prev.cursor.col = (rnd() % u64::from(cols)) as u16;

    let mut next = prev.clone();
    let step_cnt = 1 + (rnd() % 5);
    for _ in 0..step_cnt {
      match rnd() % 7 {
        0 => {
          for r in 0..usize::from(rows) {
            next.erase_row_range(r as u16, 0, cols);
            next.row_mut(r).wrapped = false;
          }
          next.move_to(0, 0, false);
          p.feed(
            ROW_TEXT_LI[(rnd() % 8) as usize].as_bytes(),
            &mut next,
            &mut rep,
          );
        }
        1 => next.scroll_up_range(0, rows - 1, 1 + (rnd() % 3) as u16),
        2 => next.scroll_down_range(0, rows - 1, 1 + (rnd() % 3) as u16),
        3 => {
          let top = (rnd() % u64::from(rows - 1)) as u16;
          let bot = top + 1 + (rnd() % u64::from(rows - 1 - top)) as u16;
          next.scroll_up_range(top, bot, 1);
        }
        4 => {
          let r = (rnd() % u64::from(rows)) as u16;
          next.erase_row_range(r, 0, cols);
          next.move_to(0, r, false);
          p.feed(
            ROW_TEXT_LI[(rnd() % 8) as usize].as_bytes(),
            &mut next,
            &mut rep,
          );
          next.row_mut(usize::from(r)).wrapped = (rnd() % 3) == 0;
        }
        5 => {
          let r = (rnd() % u64::from(rows)) as u16;
          let c = (rnd() % u64::from(cols)) as u16;
          next.move_to(c, r, false);
          next.put_char('Z');
        }
        _ => {
          let r = (rnd() % u64::from(rows)) as u16;
          let c = (rnd() % u64::from(cols)) as u16;
          next.move_to(c, r, false);
          next.put_char(' ');
        }
      }
    }
    next.cursor.row = (rnd() % u64::from(rows)) as u16;
    next.cursor.col = (rnd() % u64::from(cols)) as u16;
    assert_render_roundtrip(&prev, &next, &format!("case {case}"));
  }
  OK
}

#[test]
fn rapid_enter_tide_prompt_ssp_and_diff_roundtrip() -> Result<()> {
  let cols = 80u16;
  let rows = 11u16;
  let pre_dsr: &[u8] = b"\x1b[?2004l\x1b[?2031l\x1b[>4;0m\x1b>\r\n\x1b[m\x1b[2m\xe2\x8f\x8e\x1b[m                                                                               \r\xe2\x8f\x8e \r\x1b[K\x1b]7;file://c-us-01/root\x07\x1b]0;[c-us-01] ~\x1b\\\x1b[m\x1b]11;?\x1b\\\x1b[6n\x1b[0c";
  let post_dsr: &[u8] = b"\x1b[?2004h\x1b[?2031h\x1b[>4;1m\x1b=\x1b]133;A;click_events=1\x1b\\\x1b[m\x1b[49m\x1b[m\x1b[38;2;0;135;175m\x1b[38;2;0;175;255;1m~\x1b[38;2;95;215;0m \xe2\x9d\xae\x1b[m\x1b[m \x1b]133;B\x1b\\\x1b[K\r\x1b[61C\x1b[m \x1b[38;2;215;175;135;49mroot@c-us-01\x1b[38;2;148;148;148m \x1b[38;2;95;135;135;49m17:16\x1b[m\x1b[m\r\x1b[61C\r\x1b[4C";

  let mut host = SspHost::new(cols, rows);
  let mut client = SspClient::new(cols, rows);
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let mut prev_view = Screen::new(cols, rows);
  let mut has_prev = false;
  let mut term_screen = Screen::new(cols, rows);
  let mut term_parser = VtParser::new();
  let mut now = Instant::now();

  let pump_host_to_client = |host: &mut SspHost,
                             client: &mut SspClient,
                             pred: &mut PredictionEngine,
                             prev_view: &mut Screen,
                             has_prev: &mut bool,
                             term_screen: &mut Screen,
                             term_parser: &mut VtParser,
                             now: Instant,
                             step: &str|
   -> Result<()> {
    let frag_li = host.poll_frame_li_with_net(now, 1200, true, 250_000);
    for pkt in &frag_li {
      if let Some(upd) = client.on_wire_fragment(pkt)? {
        pred.cull(client.screen(), upd.echo_ack, now);
        let mut view = client.screen().clone();
        if pred.has_overlay(client.screen(), None) {
          pred.apply_overlay(&mut view, None, now);
        }
        let mut ansi = Vec::new();
        render_ansi(has_prev.then_some(&*prev_view), &view, &mut ansi);
        *prev_view = view.clone();
        *has_prev = true;
        let mut rep = Vec::new();
        term_parser.feed(&ansi, term_screen, &mut rep);
        for r in 0..usize::from(rows) {
          assert_eq!(
            term_screen.row(r).cell_li,
            view.row(r).cell_li,
            "step {step} row {r}"
          );
        }
        assert_eq!(
          (term_screen.cursor.row, term_screen.cursor.col),
          (view.cursor.row, view.cursor.col),
          "step {step} cursor mismatch"
        );
      }
    }
    OK
  };

  let _ = host.push_pty_bytes(post_dsr, now);
  pump_host_to_client(
    &mut host,
    &mut client,
    &mut pred,
    &mut prev_view,
    &mut has_prev,
    &mut term_screen,
    &mut term_parser,
    now,
    "init",
  )?;
  now += Duration::from_millis(20);
  if let Some(pkt) = client.build_user_msg(true, now)
    && let Ok(msg) = mpath_codec::decode_exact::<UserMsg>(&pkt)
  {
    let _ = host.on_user_msg(&msg, now);
  }

  let mut in_flight: Vec<UserMsg> = Vec::new();
  for _ in 0..6 {
    now += Duration::from_millis(30);
    let seq = client.queue_key(b"\r");
    pred.on_user_bytes(b"\r", client.screen(), seq, now);
    if let Some(pkt) = client.build_user_msg(false, now)
      && let Ok(msg) = mpath_codec::decode_exact::<UserMsg>(&pkt)
    {
      in_flight.push(msg);
    }
    let mut view = client.screen().clone();
    if pred.has_overlay(client.screen(), None) {
      pred.apply_overlay(&mut view, None, now);
    }
    assert_eq!(
      (view.cursor.row, view.cursor.col),
      (client.screen().cursor.row, client.screen().cursor.col),
      "unconfirmed Enter must not jump local cursor ahead"
    );
  }

  // Host receives Enter #1, emits intermediate pre-DSR blank cursor at (1, 0).
  let _ = host.on_user_msg(&in_flight[0], now);
  now += Duration::from_millis(20);
  let rep = host.push_pty_bytes(pre_dsr, now);
  assert!(!rep.is_empty());
  pump_host_to_client(
    &mut host,
    &mut client,
    &mut pred,
    &mut prev_view,
    &mut has_prev,
    &mut term_screen,
    &mut term_parser,
    now,
    "pre_dsr_1",
  )?;
  assert_eq!(
    pred.confirmed_epoch(),
    0,
    "pre-DSR cursor-only match must not advance confirmed_epoch"
  );
  let mut check_view = client.screen().clone();
  if pred.has_overlay(client.screen(), None) {
    pred.apply_overlay(&mut check_view, None, now);
  }
  assert_eq!(
    (check_view.cursor.row, check_view.cursor.col),
    (1, 0),
    "queued Enters must not jump cursor down after pre_dsr_1"
  );

  now += Duration::from_millis(5);
  let _ = host.push_pty_bytes(post_dsr, now);
  pump_host_to_client(
    &mut host,
    &mut client,
    &mut pred,
    &mut prev_view,
    &mut has_prev,
    &mut term_screen,
    &mut term_parser,
    now,
    "post_dsr_1",
  )?;

  // Drain queued Enters plus extra Enters past bottom scroll boundary.
  for msg in in_flight.drain(1..) {
    let act_li = host.on_user_msg(&msg, now);
    for _ in act_li {
      let _ = host.push_pty_bytes(pre_dsr, now);
      let _ = host.push_pty_bytes(post_dsr, now);
    }
  }
  for idx in 0..15u32 {
    now += Duration::from_millis(25);
    let seq = client.queue_key(b"\r");
    pred.on_user_bytes(b"\r", client.screen(), seq, now);
    if let Some(pkt) = client.build_user_msg(false, now)
      && let Ok(msg) = mpath_codec::decode_exact::<UserMsg>(&pkt)
    {
      let act_li = host.on_user_msg(&msg, now);
      for _ in act_li {
        let _ = host.push_pty_bytes(pre_dsr, now);
        if idx % 2 == 0 {
          pump_host_to_client(
            &mut host,
            &mut client,
            &mut pred,
            &mut prev_view,
            &mut has_prev,
            &mut term_screen,
            &mut term_parser,
            now,
            "scroll_pre",
          )?;
        }
        let _ = host.push_pty_bytes(post_dsr, now);
        pump_host_to_client(
          &mut host,
          &mut client,
          &mut pred,
          &mut prev_view,
          &mut has_prev,
          &mut term_screen,
          &mut term_parser,
          now,
          "scroll_post",
        )?;
      }
    }
  }
  OK
}

#[test]
fn csi_h_fast_path_respects_origin_mode() -> Result<()> {
  let mut scr_fast = Screen::new(40, 10);
  let mut scr_split = Screen::new(40, 10);
  let mut p_fast = VtParser::new();
  let mut p_split = VtParser::new();
  let mut rep_fast = Vec::new();
  let mut rep_split = Vec::new();
  let seq = b"\x1b[3;7r\x1b[?6h\x1b[5;8H\x1b[H";

  p_fast.feed(seq, &mut scr_fast, &mut rep_fast);
  for &b in seq {
    p_split.feed(&[b], &mut scr_split, &mut rep_split);
  }
  assert_eq!((scr_fast.cursor.row, scr_fast.cursor.col), (2, 0));
  assert_eq!(scr_fast.cursor, scr_split.cursor);
  OK
}

#[test]
fn render_ansi_updates_changed_grapheme_on_same_base_cell() -> Result<()> {
  let mut prev = Screen::new(20, 3);
  let mut next = Screen::new(20, 3);
  let mut p = VtParser::new();
  let mut rep = Vec::new();

  p.feed("e\u{0301}x".as_bytes(), &mut prev, &mut rep);
  p.feed("e\u{0300}y".as_bytes(), &mut next, &mut rep);

  let mut ansi = Vec::new();
  render_ansi(None, &prev, &mut ansi);
  render_ansi(Some(&prev), &next, &mut ansi);

  let mut got = Screen::new(20, 3);
  VtParser::new().feed(&ansi, &mut got, &mut rep);
  assert_eq!(got.row(0).gr_at(0), Some("\u{0300}"));
  assert_eq!(got.row(0).cell_li[1].ch, 'y');

  let mut diff = Vec::new();
  encode_diff_to_vec(Some(&prev), &next, &mut diff)?;
  let mut decoded = prev.clone();
  let mut rd = Reader::new(&diff);
  decode_apply_diff(&mut decoded, &mut rd)?;
  assert_eq!(decoded.row(0).gr_at(0), Some("\u{0300}"));
  assert_eq!(decoded.row(0).cell_li[1].ch, 'y');
  OK
}

#[test]
fn encode_diff_decode_roundtrip_fuzz() -> Result<()> {
  const SAMPLE_LI: [&str; 6] = [
    "~ ❮                                                                     root@c-us-01 16:45",
    "e\u{0301}中👨\u{200d}💻!",
    "e\u{0300}中👨\u{200d}🔧!",
    "❯ ",
    "",
    "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
  ];
  let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
  let mut rnd = || {
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    seed
  };
  let mut rep = Vec::new();
  let mut p = VtParser::new();

  for case in 0..2500u32 {
    let rows = 3 + (rnd() % 18) as u16;
    let cols = 20 + (rnd() % 70) as u16;
    let mut prev = Screen::new(cols, rows);
    for r in 0..usize::from(rows) {
      prev.move_to(0, r as u16, false);
      p.feed(
        SAMPLE_LI[(rnd() % 6) as usize].as_bytes(),
        &mut prev,
        &mut rep,
      );
    }
    prev.cursor.row = (rnd() % u64::from(rows)) as u16;
    prev.cursor.col = (rnd() % u64::from(cols)) as u16;

    let mut next = prev.clone();
    let step_cnt = 1 + (rnd() % 4);
    for _ in 0..step_cnt {
      match rnd() % 6 {
        0 => next.scroll_up_range(0, rows - 1, 1 + (rnd() % 2) as u16),
        1 => next.scroll_down_range(0, rows - 1, 1 + (rnd() % 2) as u16),
        2 => {
          let top = (rnd() % u64::from(rows - 1)) as u16;
          let bot = top + 1 + (rnd() % u64::from(rows - 1 - top)) as u16;
          next.scroll_up_range(top, bot, 1);
        }
        3 => {
          let r = (rnd() % u64::from(rows)) as u16;
          next.erase_row_range(r, 0, cols);
          next.move_to(0, r, false);
          p.feed(
            SAMPLE_LI[(rnd() % 6) as usize].as_bytes(),
            &mut next,
            &mut rep,
          );
        }
        4 => {
          let r = (rnd() % u64::from(rows)) as u16;
          let c = (rnd() % u64::from(cols)) as u16;
          next.move_to(c, r, false);
          next.put_char(' ');
        }
        _ => next.set_alt_screen((rnd() % 2) == 0, true),
      }
    }
    next.cursor.row = (rnd() % u64::from(rows)) as u16;
    next.cursor.col = (rnd() % u64::from(cols)) as u16;

    let mut wire = Vec::new();
    encode_diff_to_vec(Some(&prev), &next, &mut wire)?;
    let mut decoded = prev.clone();
    let mut r = Reader::new(&wire);
    decode_apply_diff(&mut decoded, &mut r)?;

    for idx in 0..usize::from(rows) {
      assert_eq!(
        decoded.row(idx),
        next.row(idx),
        "decode case {case} row {idx}"
      );
    }
    assert_render_roundtrip(&prev, &decoded, &format!("render case {case}"));
  }
  OK
}

#[test]
fn prediction_tentative_enter_and_wide_split_occ_trim() -> Result<()> {
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let mut host_scr = Screen::new(40, 6);
  let t0 = Instant::now();
  // Trigger mismatch so prediction_epoch jumps to confirmed_epoch + 2 = 2.
  pred.on_user_bytes(b"p", &host_scr, 1, t0);
  pred.cull(&host_scr, 1, t0 + Duration::from_millis(10));

  // Type tentative 'a' (epoch 2) then press Enter (must step epoch beyond 2 so 'a' echo
  // confirming epoch 2 does not reveal the unconfirmed Enter cursor).
  pred.on_user_bytes(b"a", &host_scr, 2, t0 + Duration::from_millis(20));
  pred.on_user_bytes(b"\r", &host_scr, 3, t0 + Duration::from_millis(30));

  host_scr.put_char('a');
  pred.cull(&host_scr, 2, t0 + Duration::from_millis(40));
  assert_eq!(pred.confirmed_epoch(), 2);

  let mut view = host_scr.clone();
  pred.apply_overlay(&mut view, None, t0 + Duration::from_millis(40));
  assert_eq!(
    (view.cursor.row, view.cursor.col),
    (0, 1),
    "confirming 'a' must not reveal unconfirmed Enter cursor"
  );

  // put_ascii_run clearing a wide-cell continuation tail must trim occ back to blank boundary.
  let mut scr = Screen::new(20, 2);
  let mut p = VtParser::new();
  let mut rep = Vec::new();
  p.feed("ab中".as_bytes(), &mut scr, &mut rep);
  assert_eq!(scr.row(0).occ, 4);
  p.feed(b"\x1b[1;3H ", &mut scr, &mut rep);
  assert_eq!(scr.row(0).occ, 2);
  p.feed(b"\x1b[1;1H  ", &mut scr, &mut rep);
  assert_eq!(scr.row(0).occ, 0);
  assert!(scr.row(0).is_blank_row());
  OK
}

#[test]
fn render_ansi_status_banner_style_id_collision_roundtrip() -> Result<()> {
  let pred = PredictionEngine::new(PredictMode::Always);
  let host_base = Screen::new(40, 4);
  let mut prev = host_base.clone();
  let banner = StatusBanner {
    text: "roam reconnect 3s".to_string(),
  };
  pred.apply_overlay(&mut prev, Some(&banner), Instant::now());

  // Next frame removes banner and interns a host SGR style onto row 0 with the same style_id.
  let mut next = host_base;
  let mut rep = Vec::new();
  VtParser::new().feed(b"\x1b[31;44mhost-text", &mut next, &mut rep);
  assert!(!prev.style_tab.is_prefix_of(&next.style_tab));
  assert_render_roundtrip(&prev, &next, "banner style_id aliasing");
  OK
}

#[test]
fn decode_apply_diff_hdr_scroll_with_colored_cursor_bg() -> Result<()> {
  let mut p = VtParser::new();
  let mut rep = Vec::new();
  let mut prev = Screen::new(20, 5);
  for r in 0..5u16 {
    prev.move_to(0, r, false);
    p.feed(format!("line-{r}").as_bytes(), &mut prev, &mut rep);
  }
  let mut next = prev.clone();
  next.scroll_up_range(0, 4, 2);
  next.move_to(0, 4, false);
  p.feed(b"tail", &mut next, &mut rep);

  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), &next, &mut wire)?;
  let mut decoded = prev.clone();
  decoded.cursor.bg = Color::indexed(1).0;
  decode_apply_diff(&mut decoded, &mut Reader::new(&wire))?;
  for r in 0..5 {
    assert_eq!(decoded.row(r), next.row(r), "hdr scroll row {r}");
  }
  OK
}

#[test]
fn prediction_right_margin_wrap_and_alt_screen_reset() -> Result<()> {
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let mut host = Screen::new(5, 3);
  host.cursor.row = 0;
  host.cursor.col = 4;
  let t0 = Instant::now();
  // First char sits at cols - 1 with wrap_pending; second char wraps to (1, 0) and sits at (1, 1).
  pred.on_user_bytes(b"xy", &host, 1, t0);
  let mut view = host.clone();
  pred.apply_overlay(&mut view, None, t0);
  assert_eq!(row_text(&view, 0), "    x");
  assert_eq!(row_text(&view, 1), "y");
  assert_eq!((view.cursor.row, view.cursor.col), (1, 1));

  // Entering alternate screen must flush pending predictions in cull.
  host.set_alt_screen(true, true);
  pred.cull(&host, 0, t0 + Duration::from_millis(10));
  let mut alt_view = host.clone();
  assert!(!pred.has_overlay(&host, None));
  pred.apply_overlay(&mut alt_view, None, t0 + Duration::from_millis(10));
  assert_eq!(row_text(&alt_view, 0), "");
  OK
}

#[test]
fn screen_wide_tail_trim_zwj_split_and_origin_mode_csi() -> Result<()> {
  let mut p = VtParser::new();
  let mut rep = Vec::new();

  // SGR ASCII overwrite and ECH onto a wide glyph tail both trim trailing blanks in `occ`.
  let mut scr = Screen::new(12, 2);
  p.feed("ab中".as_bytes(), &mut scr, &mut rep);
  p.feed(b"\x1b[1;3H\x1b[32m ", &mut scr, &mut rep);
  assert_eq!(scr.row(0).occ, 3);
  p.feed(b"\x1b[m\x1b[1;3H\x1b[X", &mut scr, &mut rep);
  assert_eq!(scr.row(0).occ, 2);

  // Combining mark after wrap_pending attaches to previous row col - 1, not next row.
  let mut scr_wrap = Screen::new(4, 2);
  p.feed(b"abcd\xcc\x81", &mut scr_wrap, &mut rep);
  assert_eq!(scr_wrap.row(0).gr_at(3), Some("\u{0301}"));
  assert!(scr_wrap.cursor.wrap_pending);
  assert_eq!((scr_wrap.cursor.row, scr_wrap.cursor.col), (0, 3));

  // Split ZWJ across two feed chunks keeps the following emoji in the same cluster.
  let mut scr_zwj = Screen::new(10, 2);
  p.feed("\u{1F468}\u{200D}".as_bytes(), &mut scr_zwj, &mut rep);
  p.feed("\u{1F469}".as_bytes(), &mut scr_zwj, &mut rep);
  assert_eq!(scr_zwj.row(0).gr_at(0), Some("\u{200D}\u{1F469}"));

  // ORIGIN mode offsets CSI E/F targets and CSI 6n / ?6n reports.
  let mut scr_ori = Screen::new(10, 6);
  p.feed(b"\x1b[2;5r\x1b[?6h\x1b[1E", &mut scr_ori, &mut rep);
  assert_eq!((scr_ori.cursor.row, scr_ori.cursor.col), (2, 0));
  rep.clear();
  p.feed(b"\x1b[6n\x1b[?6n", &mut scr_ori, &mut rep);
  assert_eq!(rep, b"\x1b[2;1R\x1b[?2;1R");
  OK
}

#[test]
fn lossy_rapid_enter_tide_prompt_never_leaves_blank_row() -> Result<()> {
  let pre_dsr: &[u8] = b"\x1b[?2004l\x1b[?2031l\x1b[>4;0m\x1b>\r\n\x1b[m\x1b[2m\xe2\x8f\x8e\x1b[m                                                                               \r\xe2\x8f\x8e \r\x1b[K\x1b]7;file://c-us-01/root\x07\x1b]0;[c-us-01] ~\x1b\\\x1b[m\x1b]11;?\x1b\\\x1b[6n\x1b[0c";
  let post_dsr: &[u8] = b"\x1b[?2004h\x1b[?2031h\x1b[>4;1m\x1b=\x1b]133;A;click_events=1\x1b\\\x1b[m\x1b[49m\x1b[m\x1b[38;2;0;135;175m\x1b[38;2;0;175;255;1m~\x1b[38;2;95;215;0m \xe2\x9d\xae\x1b[m\x1b[m \x1b]133;B\x1b\\\x1b[K\r\x1b[61C\x1b[m \x1b[38;2;215;175;135;49mroot@c-us-01\x1b[38;2;148;148;148m \x1b[38;2;95;135;135;49m17:16\x1b[m\x1b[m\r\x1b[61C\r\x1b[4C";

  let mut seed = 0x5EED_CAFE_BABE_1234_u64;
  let mut rnd = || {
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    seed
  };

  for case in 0..40u32 {
    let cols = 80u16;
    let rows = 11u16;
    let mut host = SspHost::new(cols, rows);
    let mut client = SspClient::new(cols, rows);
    let mut pred = PredictionEngine::new(PredictMode::Always);
    let mut prev_view = Screen::new(cols, rows);
    let mut has_prev = false;
    let mut term_screen = Screen::new(cols, rows);
    let mut term_parser = VtParser::new();
    let mut now = Instant::now();

    let _ = host.push_pty_bytes(post_dsr, now);
    for pkt in host.poll_frame_li(now, 1200, true) {
      if let Some(upd) = client.on_wire_fragment(&pkt)? {
        pred.cull(client.screen(), upd.echo_ack, now);
        let mut ansi = Vec::new();
        render_ansi(has_prev.then_some(&prev_view), client.screen(), &mut ansi);
        prev_view = client.screen().clone();
        has_prev = true;
        let mut rep = Vec::new();
        term_parser.feed(&ansi, &mut term_screen, &mut rep);
      }
    }

    let mut host_pending_post = false;
    let mut queued_enter_cnt = 0usize;
    let mut banner_opt: Option<StatusBanner> = None;
    for step in 0..80u32 {
      now += Duration::from_millis(20 + (rnd() % 80));
      let r = rnd() % 100;
      if r < 60 {
        let seq = client.queue_key(b"\r");
        pred.on_user_bytes(b"\r", client.screen(), seq, now);
      } else if r < 70 {
        let seq = client.queue_key(b"a");
        pred.on_user_bytes(b"a", client.screen(), seq, now);
      } else if r < 75 {
        let seq = client.queue_key(b"\x7f");
        pred.on_user_bytes(b"\x7f", client.screen(), seq, now);
      }

      if (rnd() % 100) < 12 {
        banner_opt = if banner_opt.is_none() {
          Some(StatusBanner {
            text: format!("bbb: 失联 {step}s"),
          })
        } else {
          None
        };
      }

      // Send client msg (with 25% UDP loss)
      if let Some(pkt) = client.build_user_msg((rnd() % 3) == 0, now)
        && (rnd() % 100) >= 25
        && let Ok(msg) = UserMsg::decode(&mut Reader::new(&pkt))
      {
        for act in host.on_user_msg(&msg, now) {
          if let UserAction::Input(byte_li) = act {
            for &b in &byte_li {
              if b == b'\r' {
                queued_enter_cnt += 1;
              } else if b == 0x7f {
                let _ = host.push_pty_bytes(b"\x08 \x08", now);
              } else {
                let _ = host.push_pty_bytes(&[b], now);
              }
            }
          }
        }
      }

      // Real fish emits pre_dsr, waits for DSR, draws post_dsr, then handles the next Enter.
      while queued_enter_cnt > 0 || host_pending_post {
        if host_pending_post {
          if (rnd() % 100) < 60 {
            let _ = host.push_pty_bytes(post_dsr, now);
            host_pending_post = false;
          } else {
            break;
          }
        } else {
          queued_enter_cnt -= 1;
          let _ = host.push_pty_bytes(pre_dsr, now);
          if (rnd() % 2) == 0 {
            host_pending_post = true;
            break;
          }
          let _ = host.push_pty_bytes(post_dsr, now);
        }
      }

      let frag_li = host.poll_frame_li_with_net(now, 1200, (rnd() % 4) == 0, 250_000);
      for pkt in frag_li {
        if (rnd() % 100) < 30 {
          continue;
        }
        if let Some(upd) = client.on_wire_fragment(&pkt)? {
          pred.cull(client.screen(), upd.echo_ack, now);
        }
      }

      let mut view = client.screen().clone();
      if pred.has_overlay(client.screen(), banner_opt.as_ref()) {
        pred.apply_overlay(&mut view, banner_opt.as_ref(), now);
      }
      let mut ansi = Vec::new();
      render_ansi(has_prev.then_some(&prev_view), &view, &mut ansi);
      prev_view = view.clone();
      has_prev = true;
      let mut rep = Vec::new();
      term_parser.feed(&ansi, &mut term_screen, &mut rep);

      for row_idx in 0..usize::from(rows) {
        let tr = term_screen.row(row_idx);
        let vr = view.row(row_idx);
        for c_idx in 0..usize::from(cols) {
          let tc = tr.cell_li[c_idx];
          let vc = vr.cell_li[c_idx];
          assert_eq!(
            (tc.ch, tc.attr, term_screen.style_tab.get(tc.style_id)),
            (vc.ch, vc.attr, view.style_tab.get(vc.style_id)),
            "case {case} step {step} row {row_idx} col {c_idx}"
          );
        }
      }
      assert_eq!(
        (term_screen.cursor.row, term_screen.cursor.col),
        (view.cursor.row, view.cursor.col),
        "case {case} step {step} cursor"
      );

      if !host_pending_post {
        let start_r = usize::from(banner_opt.is_some());
        let prompt_row_li: Vec<usize> = (start_r..usize::from(rows))
          .filter(|&r| row_text(&term_screen, r).contains("~ ❮"))
          .collect();
        for pair in prompt_row_li.windows(2) {
          for mid in (pair[0] + 1)..pair[1] {
            assert!(
              !row_text(&term_screen, mid).is_empty(),
              "term_screen blank row {mid} between prompts at case {case} step {step}"
            );
          }
        }
      }
    }
  }
  OK
}

/// Regression for Ghostty `OSC 133;A;click_events=1` freshline desync on coalesced rapid Enters:
/// `bbb-term` must strip `OSC 133` so an outer terminal never fires `CR+LF` before `render_ansi`,
/// and must re-anchor via explicit `CUP` after any passthrough OSC (such as `OSC 7`).
#[test]
fn rapid_enter_ghostty_osc133_freshline_and_osc_cup_sync() -> Result<()> {
  let feed_ghostty_strict = |parser: &mut VtParser, scr: &mut Screen, byte_li: &[u8]| {
    let mut rep = Vec::new();
    let mut i = 0usize;
    while i < byte_li.len() {
      if byte_li[i..].starts_with(b"\x1b]133;") {
        let rest = &byte_li[i + 6..];
        let bel_end = rest.iter().position(|&b| b == 0x07).map(|p| (p, 1usize));
        let st_end = rest
          .windows(2)
          .position(|w| w == b"\x1b\\")
          .map(|p| (p, 2usize));
        if let Some((end_rel, term_len)) = match (bel_end, st_end) {
          (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
          (a, b) => a.or(b),
        } {
          let sub = &rest[..end_rel];
          if (sub.starts_with(b"A") || sub.starts_with(b"L")) && scr.cursor.col > 0 {
            parser.feed(b"\r\n", scr, &mut rep);
          }
          i += 6 + end_rel + term_len;
          continue;
        }
      }
      let next = byte_li[i + 1..]
        .windows(6)
        .position(|w| w == b"\x1b]133;")
        .map_or(byte_li.len(), |p| i + 1 + p);
      parser.feed(&byte_li[i..next], scr, &mut rep);
      i = next;
    }
  };

  let cols = 80u16;
  let rows = 5u16;
  let mut host = SspHost::new(cols, rows);
  let mut client = SspClient::new(cols, rows);
  let mut prev_view = Screen::new(cols, rows);
  let mut has_prev = false;
  let mut ghostty_scr = Screen::new(cols, rows);
  let mut ghostty_parser = VtParser::new();
  let mut now = Instant::now();

  let prompt_seq = |dir: &str| {
    format!(
      "\x1b]7;file://c-us-01/{dir}\x07\x1b]133;A;click_events=1\x07~ ❮\x1b[59Croot@c-us-01 19:44\x1b]133;B\x07\r\x1b[4C"
    )
    .into_bytes()
  };

  let mut raw_stream = Vec::new();
  // Frame 0: initial prompt on row 0 (cursor at (0, 4)).
  let _ = host.push_pty_bytes(&prompt_seq("root"), now);
  for f in host.poll_frame_li(now, 4096, true) {
    if client.on_wire_fragment(&f)?.is_some() {
      let mut ansi = Vec::new();
      render_ansi(has_prev.then_some(&prev_view), client.screen(), &mut ansi);
      raw_stream.extend_from_slice(&ansi);
      feed_ghostty_strict(&mut ghostty_parser, &mut ghostty_scr, &ansi);
      prev_view = client.screen().clone();
      has_prev = true;
    }
  }

  // Frames 1..6: coalesced pre_dsr (`\r\n`) + OSC 7 + OSC 133;A/B + prompt across mid-screen and bottom scroll.
  for step in 1..=6u32 {
    now += Duration::from_millis(30);
    let mut coalesced = b"\r\n".to_vec();
    coalesced.extend_from_slice(&prompt_seq(&format!("dir{step}")));
    let _ = host.push_pty_bytes(&coalesced, now);
    for f in host.poll_frame_li(now, 4096, true) {
      if client.on_wire_fragment(&f)?.is_some() {
        let mut ansi = Vec::new();
        render_ansi(has_prev.then_some(&prev_view), client.screen(), &mut ansi);
        let ansi_str = String::from_utf8_lossy(&ansi);
        assert!(
          !ansi_str.contains("\x1b]133;"),
          "step {step} leaked OSC 133: {ansi_str:?}"
        );
        if ansi_str.contains("\x1b]7;") {
          let after_bsu = ansi_str
            .split_once("\x1b[?2026h")
            .map_or("", |(_, tail)| tail);
          assert!(
            after_bsu.starts_with("\x1b["),
            "step {step} must explicitly move via CSI after OSC 7, got {ansi_str:?}"
          );
          assert!(
            !after_bsu.starts_with("\r\n"),
            "step {step} must not use relative CRLF right after OSC 7, got {ansi_str:?}"
          );
        }
        raw_stream.extend_from_slice(&ansi);
        feed_ghostty_strict(&mut ghostty_parser, &mut ghostty_scr, &ansi);
        prev_view = client.screen().clone();

        for r in 0..=usize::from(client.screen().cursor.row) {
          assert!(
            row_text(&ghostty_scr, r).contains("~ ❮"),
            "step {step} blank/missing prompt at row {r}: {:?}",
            (0..usize::from(rows))
              .map(|i| row_text(&ghostty_scr, i))
              .collect::<Vec<_>>()
          );
        }
        assert_eq!(
          (ghostty_scr.cursor.row, ghostty_scr.cursor.col),
          (client.screen().cursor.row, 4),
          "step {step} cursor desynced from last prompt"
        );
      }
    }
  }
  assert!(!String::from_utf8_lossy(&raw_stream).contains("\x1b]133;"));
  OK
}

#[test]
fn ssp_sync_preserves_wrap_pending_alt_resize_and_il_col() -> Result<()> {
  let mut host = Screen::new(5, 4);
  let mut p = VtParser::new();
  let mut rep = Vec::new();
  p.feed(b"abcde", &mut host, &mut rep);
  assert!(host.cursor.wrap_pending);

  let base = Screen::new(5, 4);
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&base), &host, &mut wire)?;
  let mut synced = base;
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;
  assert!(synced.cursor.wrap_pending);

  let mut pred = PredictionEngine::new(PredictMode::Always);
  pred.on_user_bytes(b"f", &synced, 1, Instant::now());
  let mut view = synced.clone();
  pred.apply_overlay(&mut view, None, Instant::now());
  assert_eq!(row_text(&view, 0), "abcde");
  assert_eq!(row_text(&view, 1), "f");

  let mut alt_scr = Screen::new(10, 5);
  p.feed(b"0\r\n1\r\n2\r\n3\r\n4\x1b[?1049h", &mut alt_scr, &mut rep);
  assert_eq!(alt_scr.saved_primary.row, 4);
  alt_scr.resize(10, 3);
  assert_eq!(alt_scr.saved_primary.row, 2);
  p.feed(b"\x1b[?1049l", &mut alt_scr, &mut rep);
  assert_eq!(alt_scr.cursor.row, 2);
  assert_eq!(row_text(&alt_scr, 2), "4");

  p.feed(b"\x1b[2;4H\x1b[L", &mut alt_scr, &mut rep);
  assert_eq!(alt_scr.cursor.col, 0);
  assert!(!alt_scr.cursor.wrap_pending);
  OK
}

/// A lost frame must self-heal from the acked base as soon as the next frame is emitted, instead
/// of waiting for the retransmission timer: the client holds the acked screen, so the host sends a
/// diff from there when it costs little more than the optimistic one.
#[test]
fn prospective_resend_heals_lost_frame_without_rto() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let mut cli = SspClient::new(40, 8);
  let t0 = Instant::now();

  host.push_pty_bytes(b"first\r\n", t0);
  let f1_li = host.poll_frame_li(t0 + Duration::from_millis(20), 1024, true);
  assert!(!f1_li.is_empty());
  for f in &f1_li {
    assert!(cli.on_wire_fragment(f)?.is_some());
  }

  // Acknowledge frame 1 so the host has a guaranteed base snapshot.
  let hb = cli
    .build_user_msg(true, t0 + Duration::from_millis(21))
    .expect("heartbeat");
  let msg = UserMsg::decode(&mut Reader::new(&hb))?;
  let _ = host.on_user_msg(&msg, t0 + Duration::from_millis(21));

  // Frame 2 is emitted but lost on the wire.
  host.push_pty_bytes(b"second\r\n", t0 + Duration::from_millis(30));
  let f2_lost = host.poll_frame_li(t0 + Duration::from_millis(50), 1024, false);
  assert!(!f2_lost.is_empty(), "frame 2 must be emitted");

  // Frame 3 is emitted before the ACK timeout; prospective resend must target the acked base.
  host.push_pty_bytes(b"third\r\n", t0 + Duration::from_millis(60));
  let f3_li = host.poll_frame_li(t0 + Duration::from_millis(80), 1024, false);
  assert!(!f3_li.is_empty(), "frame 3 must be emitted");
  let mut applied = false;
  for f in &f3_li {
    applied |= cli.on_wire_fragment(f)?.is_some();
  }
  assert!(
    applied,
    "the acked-base retransmission must apply without a timeout"
  );
  assert_eq!(row_text(cli.screen(), 0), "first");
  assert_eq!(row_text(cli.screen(), 1), "second");
  assert_eq!(row_text(cli.screen(), 2), "third");
  OK
}

/// A batch of consecutive resizes must collapse into one PTY notification, while a keystroke
/// between two resizes keeps them separate and ordered.
#[test]
fn host_merges_consecutive_resize_actions() -> Result<()> {
  let mut host = SspHost::new(80, 24);
  let t0 = Instant::now();
  let msg = UserMsg {
    base_seq: 1,
    ack_host_num: 0,
    event_li: vec![
      UserEvent::Resize {
        col_cnt: 81,
        row_cnt: 24,
      },
      UserEvent::Resize {
        col_cnt: 90,
        row_cnt: 30,
      },
      UserEvent::Key(b"x".to_vec()),
      UserEvent::Resize {
        col_cnt: 100,
        row_cnt: 40,
      },
    ],
  };
  let action_li = host.on_user_msg(&msg, t0);
  assert_eq!(
    action_li,
    vec![
      UserAction::Resize {
        col_cnt: 90,
        row_cnt: 30
      },
      UserAction::Input(b"x".to_vec()),
      UserAction::Resize {
        col_cnt: 100,
        row_cnt: 40
      },
    ]
  );
  assert_eq!(
    (host.current_screen().cols, host.current_screen().rows),
    (100, 40)
  );
  OK
}

/// Builds a small screen whose every row carries a distinct, searchable word.
fn labelled_screen(parser: &mut VtParser, row_cnt: u16, label_li: &[&str]) -> Screen {
  let mut screen = Screen::new(24, row_cnt);
  let mut reply = Vec::new();
  for (idx, label) in label_li.iter().enumerate() {
    let seq = format!("\x1b[{};1H{label}", idx + 1);
    parser.feed(seq.as_bytes(), &mut screen, &mut reply);
  }
  screen
}

/// Scrolling moves every row, but none of the moved text may be re-encoded: the renderer has to
/// turn the shift into a terminal scroll and only repaint the row that actually scrolled in.
#[test]
fn render_scroll_skips_retyping_moved_rows() -> Result<()> {
  let mut parser = VtParser::new();
  let prev = labelled_screen(
    &mut parser,
    6,
    &["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"],
  );
  let mut next = prev.clone();
  let mut reply = Vec::new();
  parser.feed(b"\x1b[6;1H\r\n", &mut next, &mut reply);
  assert_eq!(row_text(&next, 0), "bravo");
  assert_eq!(row_text(&next, 4), "foxtrot");
  assert_eq!(row_text(&next, 5), "");

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &next, &mut ansi);
  let out = String::from_utf8_lossy(&ansi);
  for moved in ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"] {
    assert!(
      !out.contains(moved),
      "scrolled row {moved:?} must not be re-encoded: {out:?}"
    );
  }
  assert_eq!(
    (next.cursor.row, next.cursor.col),
    (5, 0),
    "LF at the bottom leaves the cursor at column 0 of the new last row"
  );
  assert_render_roundtrip(&prev, &next, "full-screen scroll");

  // A partial scroll region (DECSTBM) must also only repaint the rows that entered it.
  let prev = labelled_screen(
    &mut parser,
    6,
    &["TOP", "one", "two", "three", "four", "BOT"],
  );
  let mut next = prev.clone();
  parser.feed(b"\x1b[2;5r\x1b[2;1H\n", &mut next, &mut reply);
  parser.feed(b"\x1b[r", &mut next, &mut reply);
  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &next, &mut ansi);
  let out = String::from_utf8_lossy(&ansi);
  for fixed in ["TOP", "BOT"] {
    assert!(
      !out.contains(fixed),
      "rows outside the scroll region must stay untouched: {out:?}"
    );
  }
  assert_render_roundtrip(&prev, &next, "region scroll");
  OK
}

/// IL/DL shift whole rows: only the exposed blank row may be painted, never the moved rows.
#[test]
fn render_insert_and_delete_line_skip_moved_rows() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let prev = labelled_screen(
    &mut parser,
    6,
    &["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"],
  );

  let mut ins = prev.clone();
  parser.feed(b"\x1b[3;1H\x1b[L", &mut ins, &mut reply);
  assert_eq!(row_text(&ins, 2), "");
  assert_eq!(row_text(&ins, 3), "charlie");
  assert_eq!(row_text(&ins, 5), "echo");
  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &ins, &mut ansi);
  let out = String::from_utf8_lossy(&ansi);
  for untouched in ["alpha", "bravo"] {
    assert!(
      !out.contains(untouched),
      "unchanged row {untouched:?} must not be re-encoded after IL: {out:?}"
    );
  }
  assert_render_roundtrip(&prev, &ins, "insert line");

  let mut del = prev.clone();
  parser.feed(b"\x1b[2;1H\x1b[M", &mut del, &mut reply);
  assert_eq!(row_text(&del, 1), "charlie");
  assert_eq!(row_text(&del, 4), "foxtrot");
  assert_eq!(row_text(&del, 5), "");
  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &del, &mut ansi);
  let out = String::from_utf8_lossy(&ansi);
  for untouched in ["alpha", "charlie"] {
    assert!(
      !out.contains(untouched),
      "unchanged row {untouched:?} must not be re-encoded after DL: {out:?}"
    );
  }
  assert_render_roundtrip(&prev, &del, "delete line");
  OK
}

/// Only the cell whose rendition changed is re-encoded; neighbours keep their glyphs and the
/// cursor/attribute state stays exact across underline-on and underline-off frames.
#[test]
fn render_attribute_only_change_touches_one_cell() -> Result<()> {
  let mut parser = VtParser::new();
  let mut reply = Vec::new();
  let mut prev = Screen::new(24, 3);
  parser.feed(b"abcdefghij", &mut prev, &mut reply);

  // Same glyph, now underlined: an attribute-only cell change.
  let mut next = prev.clone();
  parser.feed(b"\x1b[1;3H\x1b[4mc", &mut next, &mut reply);
  assert_eq!(row_text(&next, 0), "abcdefghij");
  assert_ne!(next.row(0).cell_li[2].attr & attr::UNDERLINE, 0);
  assert_eq!(next.row(0).cell_li[1].attr & attr::UNDERLINE, 0);

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &next, &mut ansi);
  let out = String::from_utf8_lossy(&ansi);
  assert!(out.contains("4m"), "underline must be enabled: {out:?}");
  assert!(!out.contains("ab"), "unchanged prefix re-encoded: {out:?}");
  assert!(!out.contains("def"), "unchanged suffix re-encoded: {out:?}");
  assert_render_roundtrip(&prev, &next, "underline on");

  let mut cleared = next.clone();
  parser.feed(b"\x1b[1;3H\x1b[24mc", &mut cleared, &mut reply);
  assert_eq!(cleared.row(0).cell_li[2].attr & attr::UNDERLINE, 0);
  let mut ansi = Vec::new();
  render_ansi(Some(&next), &cleared, &mut ansi);
  assert_render_roundtrip(&next, &cleared, "underline off");

  // Foreground colour only, no glyph change: the cell must be repainted with the new SGR.
  let mut recoloured = cleared.clone();
  parser.feed(b"\x1b[1;5H\x1b[31me", &mut recoloured, &mut reply);
  assert_eq!(row_text(&recoloured, 0), "abcdefghij");
  let mut ansi = Vec::new();
  render_ansi(Some(&cleared), &recoloured, &mut ansi);
  assert_render_roundtrip(&cleared, &recoloured, "fg colour only");
  OK
}

/// A frame whose content is byte-identical must produce no terminal body at all.
#[test]
fn render_identical_screen_emits_nothing() -> Result<()> {
  let mut parser = VtParser::new();
  let screen = labelled_screen(
    &mut parser,
    5,
    &["alpha", "bravo", "charlie", "delta", "echo"],
  );
  let mut ansi = Vec::new();
  render_ansi(Some(&screen), &screen, &mut ansi);
  assert!(
    ansi.is_empty(),
    "unchanged frame must be skipped entirely, got {:?}",
    String::from_utf8_lossy(&ansi)
  );

  // A clone shares every row `Rc`, so the same fast path must hold for a fresh snapshot.
  let snapshot = screen.clone();
  let mut ansi = Vec::new();
  render_ansi(Some(&snapshot), &screen, &mut ansi);
  assert!(ansi.is_empty());
  OK
}

/// Every escape construct must parse identically whether it arrives in one chunk or split at
/// every byte boundary: the table DFA and the CSI fast scanner must agree on state.
#[test]
fn escape_stream_is_chunking_invariant() -> Result<()> {
  let mut stream = Vec::new();
  stream.extend_from_slice(b"A\x1b[1;31mB\x1b[0mC");
  stream.extend_from_slice(b"\x1b[38;2;1;2;3mX\x1b[m");
  stream.extend_from_slice(b"\x1b[2;3Hhello");
  stream.extend_from_slice(b"\x1b]0;ti\x1b\\tle\x07");
  stream.extend_from_slice(b"\x1b]2;tItle\x1bZ");
  stream.extend_from_slice(b"\x1bP3;4|payload\x1b\\");
  stream.extend_from_slice(b"\x1b(0lqk\x1b(B");
  stream.extend_from_slice(b"\x1b[1\n2H");
  stream.extend_from_slice(b"\x1b[?25l\x1b[?25h\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14m!");
  stream.extend_from_slice(b"\x1b[1?2mjunk\x1b[4:3mZ");
  stream.extend_from_slice(b"\x1b[ q\x1b[!p\x1b[<u");
  stream.extend_from_slice("中文\u{200d}👨‍👩‍👧‍👦tail\r\n".as_bytes());
  stream.extend_from_slice(b"\x1b[?1049h\x1b[5;10r\x1b[3S\x1b[?1049l\x1b[?2026h\x1b[?2026l");

  let mut whole = VtParser::new();
  let mut whole_screen = Screen::new(24, 8);
  let mut whole_reply = Vec::new();
  whole.feed(&stream, &mut whole_screen, &mut whole_reply);

  let mut split = VtParser::new();
  let mut split_screen = Screen::new(24, 8);
  let mut split_reply = Vec::new();
  for b in &stream {
    split.feed(from_ref(b), &mut split_screen, &mut split_reply);
  }

  assert_eq!(
    whole_reply, split_reply,
    "reply bytes must not depend on chunking"
  );
  // Generation counters legitimately differ (a bulk run marks a row once, single bytes mark it per
  // byte), so compare what the user sees: a full repaint plus the observable cursor/mode state.
  let mut whole_ansi = Vec::new();
  render_ansi(None, &whole_screen, &mut whole_ansi);
  let mut split_ansi = Vec::new();
  render_ansi(None, &split_screen, &mut split_ansi);
  assert_eq!(
    String::from_utf8_lossy(&whole_ansi),
    String::from_utf8_lossy(&split_ansi),
    "rendered screen must not depend on chunking"
  );
  assert_eq!(whole_screen.cursor, split_screen.cursor);
  assert_eq!(whole_screen.mode, split_screen.mode);
  assert_eq!(whole_screen.title, split_screen.title);
  assert_eq!(whole_screen.bell_cnt, split_screen.bell_cnt);
  OK
}

/// A control byte inside a CSI parameter run executes where it sits and the sequence continues.
#[test]
fn c0_inside_csi_params_executes_and_resumes() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(16, 4);
  let mut reply = Vec::new();
  parser.feed(b"\x1b[1;3H\x1b[2\nCX", &mut screen, &mut reply);
  // The `\n` executes as a linefeed inside the parameter run, then `C` finishes `CSI 2 C`
  // from column 2, so `X` lands on the next row.
  assert_eq!(screen.cursor.row, 1);
  assert_eq!(screen.cursor.col, 5);
  assert_eq!(row_text(&screen, 1), "    X");
  OK
}

/// A private marker after the parameter section starts aborts the sequence instead of applying it.
#[test]
fn private_marker_after_params_is_ignored() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(16, 4);
  let mut reply = Vec::new();
  parser.feed(b"\x1b[1?2mAB", &mut screen, &mut reply);
  assert_eq!(screen.row(0).cell_li[0].attr, 0);
  assert_eq!(row_text(&screen, 0), "AB");
  OK
}

/// An OSC string cut short by `ESC` restarts in Escape state, so trailing SGR still applies.
#[test]
fn osc_aborted_by_escape_keeps_following_sequence() -> Result<()> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(16, 4);
  let mut reply = Vec::new();
  parser.feed(b"\x1b]8;;https://x\x1b[31mR", &mut screen, &mut reply);
  assert_eq!(row_text(&screen, 0), "R");
  assert_eq!(screen.cell_style(0, 0).fg, Color::indexed(1).0);
  OK
}

/// The per-session dictionary must train on early diffs, announce itself in-band, and round-trip
/// every later frame byte-for-byte while shrinking the wire.
#[test]
fn ssp_session_dictionary_roundtrips_and_shrinks_frames() -> Result<()> {
  let mut host = SspHost::new(100, 30);
  let mut cli = SspClient::new(100, 30);
  let t0 = Instant::now();

  let visual = |screen: &Screen| {
    let mut out = Vec::new();
    render_ansi(None, screen, &mut out);
    out
  };

  let mut wire_bytes = 0usize;
  for round in 0..28u32 {
    let now = t0 + Duration::from_millis(50 * u64::from(round) + 20);
    // A TUI-style repaint where every row changes by a digit but keeps a long constant skeleton,
    // which is exactly the traffic a session dictionary is meant to shrink.
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"\x1b[2J\x1b[H");
    for line in 0..20 {
      chunk.extend_from_slice(
        format!(
          "\x1b[1;32mworker\x1b[0m task {line:02} step {round:03} status=ok payload=0xdeadbeef 中文日志 tail\r\n"
        )
        .as_bytes(),
      );
    }
    host.push_pty_bytes(&chunk, now);
    let frag_li = host.poll_frame_li(now, 1200, true);
    assert!(!frag_li.is_empty(), "round {round} must emit a frame");
    for f in &frag_li {
      wire_bytes += f.len();
      let _ = cli.on_wire_fragment(f)?;
    }
    assert_eq!(
      visual(cli.screen()),
      visual(host.current_screen()),
      "round {round} must decode to the host screen"
    );

    // Acknowledge so the host learns the announcement landed and can stop repeating it.
    // Heartbeat so the ack (not just events) reaches the host.
    if let Some(msg_bytes) = cli.build_user_msg(true, now + Duration::from_millis(1)) {
      let msg = UserMsg::decode(&mut Reader::new(&msg_bytes))?;
      let _ = host.on_user_msg(&msg, now + Duration::from_millis(1));
    }
  }

  let cnt = host.frame_codec_cnt();
  assert_eq!(cnt[3], 1, "the dictionary must be announced exactly once");
  assert!(
    cnt[2] > 10,
    "later frames must reuse the dictionary, got {cnt:?}"
  );
  assert!(wire_bytes > 0 && visual(cli.screen()) == visual(host.current_screen()));
  OK
}

/// A dictionary frame whose announcement never reached the client must not garble the session.
#[test]
fn ssp_dictionary_survives_lost_announcement() -> Result<()> {
  let mut host = SspHost::new(80, 24);
  let mut cli = SspClient::new(80, 24);
  let t0 = Instant::now();
  let mut dropped_intro = false;
  for round in 0..24u32 {
    let now = t0 + Duration::from_millis(50 * u64::from(round) + 20);
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"\x1b[2J\x1b[H");
    for line in 0..18 {
      chunk.extend_from_slice(
        format!(
          "\x1b[32mworker\x1b[0m task {line:02} step {round:03} status=ok payload=0xdeadbeef 中文日志 tail\r\n"
        )
        .as_bytes(),
      );
    }
    host.push_pty_bytes(&chunk, now);
    let frag_li = host.poll_frame_li(now, 1200, true);
    // Drop the first dictionary announcement on the wire.
    let is_intro = host.frame_codec_cnt()[3] > u64::from(dropped_intro);
    if is_intro && !dropped_intro {
      dropped_intro = true;
      for f in frag_li.iter().skip(1) {
        let _ = cli.on_wire_fragment(f)?;
      }
    } else {
      for f in &frag_li {
        let _ = cli.on_wire_fragment(f)?;
      }
    }
    if let Some(msg_bytes) = cli.build_user_msg(true, now + Duration::from_millis(1)) {
      let msg = UserMsg::decode(&mut Reader::new(&msg_bytes))?;
      let _ = host.on_user_msg(&msg, now + Duration::from_millis(1));
    }
  }
  assert!(
    dropped_intro,
    "the scenario must actually drop an announcement"
  );
  let mut want = Vec::new();
  render_ansi(None, host.current_screen(), &mut want);
  let mut got = Vec::new();
  render_ansi(None, cli.screen(), &mut got);
  assert_eq!(
    String::from_utf8_lossy(&got),
    String::from_utf8_lossy(&want),
    "a lost announcement must heal without corrupting the screen"
  );
  OK
}

/// `put_utf8_run` now holds one row borrow across a whole run; it must produce exactly the same
/// grid as feeding the same text one scalar at a time, including at wrap boundaries and around
/// wide glyphs. Chunking the run at arbitrary character boundaries must not change anything.
#[test]
fn utf8_run_matches_scalar_writes_on_wide_and_ascii() -> Result<()> {
  let text = "中文日志 abc 终端同步中文 宽字符 xyz 中文日志 中文 abcdef 中文中文 中";
  let cols = 23u16;
  let mut whole = Screen::new(cols, 8);
  let mut per = Screen::new(cols, 8);
  whole.put_utf8_run(text);
  for ch in text.chars() {
    per.put_char(ch);
  }
  assert_eq!(whole.cursor, per.cursor, "cursor after one run");
  for r in 0..usize::from(whole.rows) {
    let (a, b) = (whole.row(r), per.row(r));
    assert_eq!(a.cell_li, b.cell_li, "row {r} cells");
    assert_eq!(
      (a.occ, a.wrapped, a.extra.as_deref()),
      (b.occ, b.wrapped, b.extra.as_deref()),
      "row {r} metadata"
    );
  }

  // Split the same run at every character boundary and compare against the single call.
  let mut chunked = Screen::new(cols, 8);
  let mut start = 0usize;
  for (idx, _) in text.char_indices().skip(1).step_by(3) {
    chunked.put_utf8_run(&text[start..idx]);
    start = idx;
  }
  chunked.put_utf8_run(&text[start..]);
  assert_eq!(chunked.cursor, whole.cursor, "chunked cursor");
  for r in 0..usize::from(whole.rows) {
    let (a, b) = (whole.row(r), chunked.row(r));
    assert_eq!(a.cell_li, b.cell_li, "chunked row {r} cells");
    assert_eq!(
      (a.occ, a.wrapped, a.extra.as_deref()),
      (b.occ, b.wrapped, b.extra.as_deref()),
      "chunked row {r} metadata"
    );
  }

  // Overwriting a wide glyph's head clears its continuation; `occ` must shrink with it instead of
  // keeping the now-blank spacer inside the row watermark.
  let mut wide = Screen::new(4, 1);
  wide.put_utf8_run("中");
  assert_eq!(wide.row(0).occ, 2);
  wide.move_to(0, 0, false);
  wide.put_utf8_run("x");
  assert_eq!(wide.row(0).occ, 1);
  assert_eq!(row_text(&wide, 0), "x");
  OK
}

/// Repeating an identical SGR sequence must be idempotent even when it goes through the
/// repeated-sequence cache, and a shared prefix must never be mistaken for a cache hit.
#[test]
fn repeated_sgr_cache_preserves_renditions() -> Result<()> {
  let seqs = [
    "\x1b[38;2;120;200;255m",
    "\x1b[1;4;31;42m",
    "\x1b[38;5;200m",
    "\x1b[4:3m",
    "\x1b[7;9;58;2;1;2;3m",
    "\x1b[58:2:10:20:30m",
  ];
  let state = |screen: &Screen| {
    (
      screen.cursor.fg,
      screen.cursor.bg,
      screen.cursor.ul,
      screen.cursor.attr,
    )
  };
  for seq in seqs {
    let mut parser = VtParser::new();
    let mut screen = Screen::new(8, 2);
    let mut reply = Vec::new();
    // Reset first so the cached pre-state is the default rendition: every repeat below then hits
    // the repeated-sequence fast path instead of being a plain idempotent re-parse.
    parser.feed(b"\x1b[0m", &mut screen, &mut reply);
    parser.feed(seq.as_bytes(), &mut screen, &mut reply);
    let want = state(&screen);
    for _ in 0..4 {
      parser.feed(b"\x1b[0m", &mut screen, &mut reply);
      parser.feed(seq.as_bytes(), &mut screen, &mut reply);
      assert_eq!(state(&screen), want, "cached repeat of {seq:?}");
    }
  }

  // Colon sub-parameters must survive the cache with their full rendition: `58:2:r:g:b` sets the
  // underline colour, which the cached post-state has to restore.
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, 2);
  let mut reply = Vec::new();
  let rgb = Color::rgb(10, 20, 30).0;
  for _ in 0..3 {
    parser.feed(b"\x1b[0m\x1b[58:2:10:20:30m", &mut screen, &mut reply);
    assert_eq!(screen.cursor.ul, rgb, "cached 58 colon sub-parameters");
  }
  for _ in 0..3 {
    parser.feed(b"\x1b[0m\x1b[4:3m", &mut screen, &mut reply);
    assert_eq!(
      attr::underline_style(screen.cursor.attr),
      3,
      "cached 4:3 underline style"
    );
  }

  // A cached sequence must not swallow a sequence with the same leading parameters but different
  // trailing ones, or one that is a strict prefix before its final `m`.
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, 2);
  let mut reply = Vec::new();
  parser.feed(b"\x1b[0m\x1b[38;2;120;200;255m", &mut screen, &mut reply);
  let blue = screen.cursor.fg;
  parser.feed(b"\x1b[0m\x1b[38;2;120;200;254m", &mut screen, &mut reply);
  assert_ne!(screen.cursor.fg, blue, "differing parameters must re-parse");
  parser.feed(b"\x1b[0m\x1b[38;5;20m", &mut screen, &mut reply);
  let short = screen.cursor.fg;
  parser.feed(b"\x1b[0m\x1b[38;5;200m", &mut screen, &mut reply);
  assert_ne!(screen.cursor.fg, short, "shorter parameter must re-parse");

  // A cache hit requires the same pre-rendition: bold first, then red, then bold again must keep
  // the red and only re-assert bold.
  let mut parser = VtParser::new();
  let mut screen = Screen::new(8, 2);
  let mut reply = Vec::new();
  parser.feed(b"\x1b[1m", &mut screen, &mut reply);
  parser.feed(b"\x1b[31m", &mut screen, &mut reply);
  parser.feed(b"\x1b[1m", &mut screen, &mut reply);
  assert_eq!(screen.cursor.fg, Color::indexed(1).0);
  assert_ne!(screen.cursor.attr & attr::BOLD, 0);
  OK
}

/// A delayed ack must not make the host repeat the full dictionary on every frame: the
/// announcement is sent once and only re-requested when the ack window actually expires.
#[test]
fn dictionary_is_announced_once_with_delayed_acks() -> Result<()> {
  let mut host = SspHost::new(80, 24);
  let mut cli = SspClient::new(80, 24);
  let t0 = Instant::now();
  let mut deferred = None;
  for round in 0..24u32 {
    let now = t0 + Duration::from_millis(50 * u64::from(round) + 20);
    // Deliver the previous round's ack first, so the host always has one frame in flight.
    if let Some(msg) = deferred.take() {
      let _ = host.on_user_msg(&msg, now);
    }
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"\x1b[2J\x1b[H");
    for line in 0..18 {
      chunk.extend_from_slice(
        format!(
          "\x1b[32mworker\x1b[0m task {line:02} step {round:03} status=ok payload=0xdeadbeef 中文日志 tail\r\n"
        )
        .as_bytes(),
      );
    }
    host.push_pty_bytes(&chunk, now);
    for f in host.poll_frame_li(now, 1200, true) {
      let _ = cli.on_wire_fragment(&f)?;
    }
    if let Some(bytes) = cli.build_user_msg(true, now) {
      deferred = Some(UserMsg::decode(&mut Reader::new(&bytes))?);
    }
  }
  let cnt = host.frame_codec_cnt();
  assert_eq!(cnt[3], 1, "dictionary announced once, got {cnt:?}");
  assert!(
    cnt[2] > 4,
    "later frames must reuse the dictionary, got {cnt:?}"
  );
  let mut want = Vec::new();
  render_ansi(None, host.current_screen(), &mut want);
  let mut got = Vec::new();
  render_ansi(None, cli.screen(), &mut got);
  assert_eq!(
    String::from_utf8_lossy(&got),
    String::from_utf8_lossy(&want),
    "delayed acks must still converge on the host screen"
  );
  OK
}

#[test]
fn wide_ideograph_fast_path_matches_generic_across_edges() -> Result<()> {
  let feed_case = |cols: u16, rows: u16, pre: &[u8], utf8: &str| {
    let mut p_fast = VtParser::new();
    let mut p_scalar = VtParser::new();
    let mut fast = Screen::new(cols, rows);
    let mut scalar = Screen::new(cols, rows);
    let mut rep = Vec::new();
    if !pre.is_empty() {
      p_fast.feed(pre, &mut fast, &mut rep);
      p_scalar.feed(pre, &mut scalar, &mut rep);
    }
    p_fast.feed(utf8.as_bytes(), &mut fast, &mut rep);
    for ch in utf8.chars() {
      let mut enc = [0u8; 4];
      p_scalar.feed(ch.encode_utf8(&mut enc).as_bytes(), &mut scalar, &mut rep);
    }
    assert_eq!(
      (fast.cursor.row, fast.cursor.col, fast.cursor.wrap_pending),
      (
        scalar.cursor.row,
        scalar.cursor.col,
        scalar.cursor.wrap_pending
      ),
      "cursor mismatch for cols={cols} pre={pre:?} utf8={utf8:?}"
    );
    for r in 0..usize::from(rows) {
      assert_eq!(
        fast.row(r),
        scalar.row(r),
        "row {r} mismatch for cols={cols} pre={pre:?} utf8={utf8:?}"
      );
    }
  };

  // Odd/even widths and starting columns with trailing narrow ASCII must fill the last column
  // instead of wrapping early.
  feed_case(9, 4, b"", "中文中文X");
  feed_case(9, 4, b"a", "中文中文");
  feed_case(8, 4, b"a", "中文中文X");

  // Full row followed by a combining mark must attach onto the last glyph without wrapping.
  feed_case(4, 3, b"", "中文\u{0301}中");
  feed_case(4, 3, b"", "中文\u{fe0f}");

  // Autowrap off keeps the cursor parked cleanly without losing the final blank column.
  feed_case(9, 3, b"\x1b[?7l", "中文中文X");
  feed_case(9, 3, b"\x1b[?7l", "中文中文中");

  // Overwriting the continuation half of a wide glyph clears the broken partner cleanly.
  feed_case(8, 2, b"\x1b[1;2H", "中文");
  let mut p = VtParser::new();
  let mut rep = Vec::new();
  let mut over = Screen::new(8, 2);
  p.feed("中中".as_bytes(), &mut over, &mut rep);
  p.feed(b"\x1b[1;2H", &mut over, &mut rep);
  p.feed("文字".as_bytes(), &mut over, &mut rep);
  assert_eq!(over.row(0).cell_li[0].ch, ' ');
  assert_eq!(over.row(0).cell_li[1].ch, '文');
  assert_eq!(over.row(0).cell_li[3].ch, '字');
  OK
}

#[test]
fn sgr_underline_clamp_vs16_cont_bits_and_cluster_rep_safety() -> Result<()> {
  let mut p = VtParser::new();
  let mut screen = Screen::new(20, 4);
  let mut rep = Vec::new();

  // `CSI 4:256 m` must clamp to `UL_DASHED` rather than truncating `256 as u8 == 0`.
  p.feed(b"\x1b[4:256mA\x1b[0m", &mut screen, &mut rep);
  assert_eq!(
    attr::underline_style(screen.row(0).cell_li[0].attr),
    attr::UL_DASHED
  );

  // Upgrading a narrow emoji via VS16 (`U+FE0F`) must leave `WIDE_CONT` free of `WIDE`/`HAS_GRAPHEME`.
  let mut emoji_scr = Screen::new(20, 4);
  p.feed("\u{2764}\u{FE0F}".as_bytes(), &mut emoji_scr, &mut rep);
  let cont = emoji_scr.row(0).cell_li[1];
  assert!(cont.is_wide_cont());
  assert!(!cont.is_wide());
  assert!(!cont.has_grapheme());

  // Repeated grapheme-cluster cells must not emit `CSI b` (REP).
  let mut cluster_scr = Screen::new(20, 2);
  let mut payload = Vec::new();
  for _ in 0..8 {
    payload.extend_from_slice("e\u{0301}".as_bytes());
  }
  p.feed(&payload, &mut cluster_scr, &mut rep);
  let mut ansi = Vec::new();
  render_ansi(None, &cluster_scr, &mut ansi);
  assert!(!ansi.windows(1).any(|w| w == b"b"));
  let mut replayed = Screen::new(20, 2);
  VtParser::new().feed(&ansi, &mut replayed, &mut rep);
  assert_eq!(replayed.row(0).cell_li, cluster_scr.row(0).cell_li);
  assert_eq!(replayed.row(0).extra, cluster_scr.row(0).extra);

  // `RowBuf` edge guards never panic on empty/out-of-range scroll parameters.
  let mut rbuf = RowBuf::blank(4, 3);
  rbuf.scroll_up(2, 1, 1, 4, Cell::BLANK, 1);
  rbuf.scroll_up(0, 5, 1, 4, Cell::BLANK, 2);
  rbuf.scroll_down(0, 2, 0, 4, Cell::BLANK, 3);
  let mut crow = 0;
  rbuf.resize(4, 0, &mut crow, 4);
  OK
}

#[test]
fn fdict_builds_on_corpus_cap_and_decrqm_private_4_distinguished_from_irm() -> Result<()> {
  // Large diffs that saturate `DICT_MAX_BYTES` in fewer than `TRAIN_FRAME_MAX` frames must still
  // build and evaluate the dictionary instead of staying wedged in `Training`.
  let mut enc = DictEncoder::new();
  let mut sample = Vec::with_capacity(20 * 1024);
  for i in 0..400u32 {
    sample
      .extend_from_slice(format!("worker task {i:04} status=ok payload=0xdeadbeef\n").as_bytes());
  }
  assert!(!enc.observe(&sample));
  assert!(
    enc.observe(&sample),
    "dictionary must transition out of Training once corpus cap is reached"
  );

  // `CSI ? 4 $ p` queries DEC private mode 4 (DECSCLM, unsupported -> 0), whereas `CSI 4 $ p`
  // queries ANSI mode 4 (IRM).
  let mut p = VtParser::new();
  let mut scr = Screen::new(20, 4);
  let mut rep = Vec::new();
  p.feed(b"\x1b[4h\x1b[?4$p\x1b[4$p", &mut scr, &mut rep);
  assert_eq!(String::from_utf8(rep)?, "\x1b[?4;0$y\x1b[4;1$y");
  OK
}
