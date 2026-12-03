# Terminal State Machine, State Synchronization, and Local Prediction

`bbb-term` is a zero-runtime, no-external-I/O terminal engine composed of a VT500/xterm/OSC parser, a screen diff algorithm, a state synchronization protocol (SSP), and adaptive key prediction, using [autozstd](https://crates.io/crates/autozstd) and [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) for compression and encoding.

The server parses terminal output into a grid state and transmits only screen differential snapshots, allowing the client to still converge to a consistent screen under packet loss, roaming, or high-latency networks.

## Performance

${ ./bench/overview.md }

## Usage and API

```rust
//! Demonstrates `SspHost`, fragmented synchronization to `SspClient`, screen diffing, and local input prediction.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // Client queues key presses and immediately performs adaptive local prediction echo on the local screen layer
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Remote PTY echoes characters and packs SSP compressed state fragments
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Client reassembles state fragments and converges confirmed local predictions
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // Encodes incremental state frames and replays locally, then generates ANSI control sequences to refresh the terminal
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### Terminal Parsing and Screen Grid

- `VtParser::feed`: Scans ASCII consecutive printable segments and CSI / OSC / SGR / DECRQM / Kitty keyboard protocol / `DECSCUSR` cursor style sequences to update `Screen`; handles DEC tab character sets, `IRM` insert mode, custom tab stops, boundary clamping of `CUU`/`CUD` within scroll regions, and modes such as `?5` reverse video, `?1007` alternate screen buffer, and `?1048` cursor save.
- `Screen`: Maintains main and alternate buffers with scroll regions; each `Cell` is fixed at 8 bytes, colors are stored in a per-screen shared `StyleTable`; a 200×60 screen uses approximately 96 KiB.
- Grapheme clusters: combining diacritical marks, `U+200D` zero-width joiner, `U+FE0F` variation selector, and regional indicator flags remain intact through parsing, diffing, and ANSI rendering; plain-text lines allocate no extra memory.

### State Diffing and Terminal Sequence Rendering

- `encode_diff_to_vec` / `decode_apply_diff`: Encode and decode incremental frames with row-level dirty regions and minimal scroll hints.
- `render_ansi`: Writes directly to `Vec<u8>`, emitting only minimal cursor positioning, color switches, localized erase, and repeated-character `REP` sequences; `DECSCNM` reverse video and `?1007` alternate screen buffer modes are synchronized to the outer terminal as they change.

### State Synchronization Protocol and Input Prediction

- `SspHost` / `SspClient`: Provides an 8 ms coalescing window, line-rate backoff retransmission of frame fragments, acknowledgment convergence, and terminal size synchronization; during `DEC 2026` synchronized output, entire frames are aggregated, and after frame loss, retransmission prioritizes confirmed snapshots.
- `PredictionEngine`: Supports four modes — `Adaptive`, `Always`, `Never`, and `Experimental`. Inline insertion and backspace shift all text after the cursor right or left; lines containing wide characters or grapheme clusters degrade to overwrite. New characters inherit the style of the left cell; the true style is propagated only after server confirmation. Mismatches invalidate that prediction generation and all later ones; no-echo contexts such as password fields are never confirmed. Prediction remains open before confirmation (hysteresis); prolonged unconfirmed states display an underscore to indicate lag. `StatusBanner` can render reconnection and weak-network indicator banners.

## Performance Benchmark Details

${ ./bench/detail.md }
