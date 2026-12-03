# Makina ng estado ng terminal, pag-akma ng estado at lokal na paghula

Ang `bbb-term` ay isang terminal engine na walang runtime at walang external na I/O; binubuo ito ng VT500/xterm/OSC parser, screen diff algorithm, state synchronization protocol (SSP) at adaptive na key prediction, at gumagamit ng [autozstd](https://crates.io/crates/autozstd) at [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) para sa compression encoding.

Ang server ay nag-a-parse ng terminal output bilang grid state at nagpapadala lamang ng screen diff snapshot; maaari ring mag-konberhensi ang client sa isang pantay-pantay na screen kahit may packet loss, roaming, o high-latency network.

## Pagganap

${ ./bench/overview.md }

## Paggamit at Interface

```rust
//! Demo ng `SspHost`, sharding sync papuntang `SspClient`, screen diff at lokal na input prediction.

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

  // Ang client ay nag-a-queue ng key presses at agad naglilipat ng adaptive na prediction echo sa lokal na screen layer.
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Ang remote PTY ay nag-e-echo ng mga character at nagpapakupkop ng SSP compressed state shards.
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Ang client ay nagre-reassemble ng mga state shards at nag-konberhensi ng mga na-acknowledge na lokal na prediction.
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

  // Nag-e-encode ng incremental state frame at nag-replay sa lokal, pagkatapos ay nag-generate ng ANSI control sequence para sa pag-refresh ng terminal.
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

### Pag-a-parse ng terminal at screen grid

- `VtParser::feed`: nag-e-scan ng mga continuous printable na segment ng ASCII at mga CSI / OSC / SGR / DECRQM / Kitty keyboard protocol / `DECSCUSR` cursor style sequence at nag-u-update ng `Screen`; nagsasagawa ng DEC tab character sets, `IRM` insert mode, custom tab stops, `CUU`/`CUD` boundary clamping sa loob ng scroll region, at mga mode tulad ng `?5` reverse video, `?1007` alternate screen, `?1048` cursor save.
- `Screen`: nagpapanatili ng primary at alternate buffer at scroll region; bawat `Cell` ay fixed na 8 bytes, ang mga kulay ay nakalagay sa per-screen shared na `StyleTable`, at ang 200×60 screen ay humihigit sa 96 KiB.
- Mga grapheme cluster: ang combined diacritics, `U+200D` zero-width joiner, `U+FE0F` variation selector at regional flags ay nabibigyang-buo sa parsing, diff at ANSI rendering; ang mga pure text line ay hindi nag-a-allocate ng extra memory.

### Pagkakaiba ng estado at rendering ng terminal sequence

- `encode_diff_to_vec` / `decode_apply_diff`: encoding at decoding ng mga incremental frame para sa row-level na dirty regions at minimum na scroll hints.
- `render_ansi`: direktang nagsusulat sa `Vec<u8>`, nag-o-output lamang ng minimum na cursor positioning, color switching, partial erase at repeated character `REP` sequences; ang `DECSCNM` reverse video at `?1007` alternate screen ay nakaka-sync sa outer terminal kapag nagbago ang mode.

### State Synchronization Protocol at Input Prediction

- `SspHost` / `SspClient`: nag-a-offer ng 8 ms merge window, line-rate backoff retransmission ng mga frame shards, acknowledgment convergence at terminal size synchronization; sa loob ng `DEC 2026` synchronous output, ang buong frame ay nag-a-aggregate, at pagkatapos ng frame loss, mas pinuprioridad ang retransmission mula sa na-acknowledge na snapshot.
- `PredictionEngine`: sumusuporta sa `Adaptive`, `Always`, `Never`, at `Experimental` na apat na mode. Ang inline insertion at backspace ay nagpapatagilis ng lahat ng text sa kanan ng cursor pakawalan o pakaliwa; ang mga linya na may wide characters at grapheme clusters ay nagiging overlay; ang mga bagong character ay gumagamit ng estilo ng cell sa kaliwa, at pagkatapos ng server confirmation, ang tunay na estilo ay magpapa-extend. Ang mismatch ay nagpapawala lamang ng prediction generation na iyon at mga mas muling generation; sa mga scenario na walang echo tulad ng password fields, hindi kailanman na-acknowledge; bago ang confirmation, hindi nililita ang prediction (hysteresis), at kapag matagal nang hindi na-acknowledge, ang underline ang ginagawang indicator ng lag. Ang `StatusBanner` ay maaaring mag-render ng reconnect at weak network banner.

## Detalye ng performance benchmark

${ ./bench/detail.md }
