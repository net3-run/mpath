//! Mosh-parity prediction tests: mid-line shifts, granular epoch kills, password-box credit
//! rules, and the Ghostty/Tide rapid-Enter prompt path.

use std::time::{Duration, Instant};

use aok::{OK, Result};
use bbb_term::{PredictMode, PredictionEngine, Screen, SspClient, SspHost, UserAction, UserMsg};
use ctor::ctor;
use mpath_codec::{Decode, Reader};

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

/// Typing in front of existing text shifts the tail one column right, so the predicted line is
/// the one a line editor will redraw rather than an overwrite of the cell under the cursor.
#[test]
fn midline_insert_shifts_tail_right_and_confirms() -> Result<()> {
  let mut host = Screen::new(24, 4);
  host.put_utf8_run("abcd");
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let t0 = Instant::now();

  // Three left arrows park the predicted cursor between 'a' and 'b'.
  pred.on_user_bytes(b"\x1b[D\x1b[D\x1b[D", &host, 1, t0);
  pred.on_user_bytes(b"x", &host, 2, t0 + Duration::from_millis(1));
  let mut view = host.clone();
  pred.apply_overlay(&mut view, None, t0 + Duration::from_millis(1));
  assert_eq!(row_text(&view, 0), "axbcd");
  assert_eq!((view.cursor.row, view.cursor.col), (0, 2));

  // The shell line editor redraws the line and parks the cursor after 'x'.
  let mut echoed = Screen::new(24, 4);
  echoed.put_utf8_run("axbcd");
  echoed.move_to(2, 0, false);
  pred.cull(&echoed, 2, t0 + Duration::from_millis(10));
  assert_eq!(pred.confirmed_epoch(), 1);
  let mut after = echoed.clone();
  pred.apply_overlay(&mut after, None, t0 + Duration::from_millis(10));
  assert_eq!(row_text(&after, 0), "axbcd");
  assert_eq!(after.cursor.col, 2);
  OK
}

/// Backspacing inside a line closes the gap: everything to the right shifts left and the old last
/// column is erased, matching the host line editor's redraw.
#[test]
fn midline_backspace_shifts_tail_left_and_confirms() -> Result<()> {
  let mut host = Screen::new(24, 4);
  host.put_utf8_run("abcd");
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let t0 = Instant::now();

  pred.on_user_bytes(b"\x1b[D\x1b[D", &host, 1, t0);
  pred.on_user_bytes(b"\x7f", &host, 2, t0 + Duration::from_millis(1));
  let mut view = host.clone();
  pred.apply_overlay(&mut view, None, t0 + Duration::from_millis(1));
  assert_eq!(row_text(&view, 0), "acd");
  assert_eq!(view.cursor.col, 1);

  let mut echoed = Screen::new(24, 4);
  echoed.put_utf8_run("acd");
  echoed.move_to(1, 0, false);
  pred.cull(&echoed, 2, t0 + Duration::from_millis(10));
  assert_eq!(pred.confirmed_epoch(), 1);
  let mut after = echoed.clone();
  pred.apply_overlay(&mut after, None, t0 + Duration::from_millis(10));
  assert_eq!(row_text(&after, 0), "acd");
  OK
}

/// Wide glyphs and grapheme clusters cannot be moved half-way, so a tail containing one is never
/// shifted; the prediction degrades to an overwrite and leaves no orphan half-cell behind.
#[test]
fn wide_and_grapheme_tails_are_never_shifted() -> Result<()> {
  let mut wide = Screen::new(10, 2);
  wide.put_utf8_run("A中B");
  wide.move_to(1, 0, false);
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let t0 = Instant::now();
  pred.on_user_bytes(b"x", &wide, 1, t0);
  let mut view = wide.clone();
  pred.apply_overlay(&mut view, None, t0);
  assert_eq!(row_text(&view, 0), "Ax B");
  assert!(
    view.row(0).cell_li.iter().all(|c| c.width() != 0),
    "no wide continuation may be left without its head"
  );

  let mut cluster = Screen::new(10, 2);
  cluster.put_utf8_run("abe\u{301}");
  cluster.move_to(1, 0, false);
  let mut pred2 = PredictionEngine::new(PredictMode::Always);
  pred2.on_user_bytes(b"x", &cluster, 1, t0);
  let mut view2 = cluster.clone();
  pred2.apply_overlay(&mut view2, None, t0);
  // The overwrite lands where the cursor is; the combining scalar to the right is untouched.
  assert_eq!(row_text(&view2, 0), "axe");
  assert_eq!(
    view2.row(0).gr_at(2),
    Some("\u{301}"),
    "grapheme data must survive an unrelated overwrite"
  );
  OK
}

/// A mismatch on a tentative epoch only kills that epoch: the confirmed epoch survives, the bad
/// cell is not painted, and the cursor re-anchors on the host so the next keystroke is predicted
/// from the real position.
#[test]
fn kill_epoch_isolates_tentative_mismatch() -> Result<()> {
  let mut host = Screen::new(20, 4);
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let t0 = Instant::now();

  pred.on_user_bytes(b"ab", &host, 1, t0);
  host.put_utf8_run("ab");
  pred.cull(&host, 1, t0 + Duration::from_millis(10));
  assert_eq!(pred.confirmed_epoch(), 1);

  // Enter (tentative) followed by 'c' in the new epoch.
  pred.on_user_bytes(b"\r", &host, 2, t0 + Duration::from_millis(20));
  pred.on_user_bytes(b"c", &host, 3, t0 + Duration::from_millis(30));

  // The application consumed Enter but printed 'Z' where 'c' was predicted: tentative mismatch.
  host.linefeed();
  host.cursor.col = 0;
  host.put_char('Z');
  pred.cull(&host, 3, t0 + Duration::from_millis(40));
  assert_eq!(
    pred.confirmed_epoch(),
    1,
    "a later tentative mismatch must not roll back earlier confirmed epochs"
  );
  let mut view = host.clone();
  pred.apply_overlay(&mut view, None, t0 + Duration::from_millis(40));
  assert_eq!(row_text(&view, 1), "Z", "the bad epoch must not be painted");

  // The next keystroke starts from the host-confirmed cursor and confirms normally.
  pred.on_user_bytes(b"d", &host, 4, t0 + Duration::from_millis(50));
  let mut hidden = host.clone();
  pred.apply_overlay(&mut hidden, None, t0 + Duration::from_millis(50));
  assert_eq!(
    row_text(&hidden, 1),
    "Z",
    "a fresh tentative epoch stays hidden"
  );
  host.put_char('d');
  pred.cull(&host, 4, t0 + Duration::from_millis(60));
  assert_eq!(pred.confirmed_epoch(), 4);
  let mut shown = host.clone();
  pred.apply_overlay(&mut shown, None, t0 + Duration::from_millis(60));
  assert_eq!(row_text(&shown, 1), "Zd");
  OK
}

/// Password boxes never echo, so no prediction may ever confirm an epoch there: not a cell that
/// differs from the blank host cell, not a blank prediction matching a blank cell, and not a cell
/// whose content equals what was already on screen.
#[test]
fn password_box_never_credits_an_epoch() -> Result<()> {
  let mut host = Screen::new(40, 4);
  host.put_utf8_run("Password: ");
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let t0 = Instant::now();

  pred.on_user_bytes(b"secret", &host, 1, t0);
  pred.on_user_bytes(b"\x7fx", &host, 2, t0 + Duration::from_millis(1));
  // The no-echo prompt advances the cursor but writes no cells.
  host.cursor.col = 16;
  pred.cull(&host, 2, t0 + Duration::from_millis(10));
  assert_eq!(pred.confirmed_epoch(), 0, "no-echo prompt must not confirm");
  let mut view = host.clone();
  pred.apply_overlay(&mut view, None, t0 + Duration::from_millis(10));
  assert_eq!(row_text(&view, 0), "Password:");

  // A matched blank (backspace over an empty cell) is CorrectNoCredit as well.
  let blank = Screen::new(20, 2);
  let mut pred2 = PredictionEngine::new(PredictMode::Always);
  pred2.on_user_bytes(b"\x7f", &blank, 1, t0);
  pred2.cull(&blank, 1, t0 + Duration::from_millis(10));
  assert_eq!(pred2.confirmed_epoch(), 0);

  // A predicted glyph identical to the host cell proves nothing: it may already have been there.
  let mut same = Screen::new(3, 1);
  same.put_utf8_run("abc");
  same.move_to(2, 0, false);
  let mut pred3 = PredictionEngine::new(PredictMode::Always);
  pred3.on_user_bytes(b"c", &same, 1, t0);
  pred3.cull(&same, 1, t0 + Duration::from_millis(10));
  assert_eq!(pred3.confirmed_epoch(), 0);
  OK
}

/// Ghostty shell integration plus a Tide prompt repaint on every Enter: rapid Enters must keep the
/// predicted view identical to the host frame, never insert phantom blank rows, and keep the
/// cursor inside the screen.
#[test]
fn rapid_enter_tide_prompt_matches_host_without_phantom_rows() -> Result<()> {
  const COLS: u16 = 60;
  const ROWS: u16 = 8;
  // `OSC 133;A` freshline, a truecolour Tide prompt, `OSC 133;B` end of prompt. The parser keeps
  // the SGR prompt but drops the semantic markers, and prediction only sees the Enter bytes.
  const PROMPT: &[u8] = b"\x1b]133;A\x07\x1b[38;2;0;175;255m\xe2\x9d\xaf\x1b[0m \x1b]133;B\x07";

  let mut host = SspHost::new(COLS, ROWS);
  let mut cli = SspClient::new(COLS, ROWS);
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let mut now = Instant::now();

  host.push_pty_bytes(PROMPT, now);
  for pkt in host.poll_frame_li(now, 1200, true) {
    if let Some(update) = cli.on_wire_fragment(&pkt)? {
      pred.cull(cli.screen(), update.echo_ack, now);
    }
  }

  for step in 0..5u16 {
    let seq = cli.queue_key(b"\r");
    pred.on_user_bytes(b"\r", &cli.screen().clone(), seq, now);
    now += Duration::from_millis(5);

    let bytes = cli.build_user_msg(false, now).expect("user msg");
    let msg = UserMsg::decode(&mut Reader::new(&bytes))?;
    for action in host.on_user_msg(&msg, now) {
      if let UserAction::Input(keys) = action {
        host.push_pty_bytes(&keys, now);
      }
    }
    // The shell prints the next prompt after each accepted Enter.
    host.push_pty_bytes(b"\r\n", now);
    host.push_pty_bytes(PROMPT, now);
    for pkt in host.poll_frame_li(now, 1200, true) {
      if let Some(update) = cli.on_wire_fragment(&pkt)? {
        pred.cull(cli.screen(), update.echo_ack, now);
      }
    }
    now += Duration::from_millis(10);

    let mut view = cli.screen().clone();
    pred.apply_overlay(&mut view, None, now);
    assert!(view.cursor.row < ROWS && view.cursor.col < COLS);
    for row in 0..usize::from(ROWS) {
      assert_eq!(
        row_text(&view, row),
        row_text(cli.screen(), row),
        "step {step} row {row}: predictions diverged from the host frame"
      );
    }
  }

  // Every Enter produced exactly one prompt row; there must be no blank row wedged between them.
  let mut prompt_row_cnt = 0;
  for row in 0..usize::from(ROWS) {
    let text = row_text(cli.screen(), row);
    if text.is_empty() {
      continue;
    }
    assert_eq!(text, "❯", "unexpected row {row}: {text:?}");
    prompt_row_cnt += 1;
  }
  assert_eq!(prompt_row_cnt, 6, "initial prompt plus one per Enter");
  OK
}
