# Terminalstatemaskin, tilstandssynkronisering og lokal forudsigelse

`bbb-term` er en terminalmotor uden køretidsafhængigheder og eksterne I/O, sammensat af en VT500/xterm/OSC-parser, skærmdifferensalgoritme, tilstandssynkroniseringsprotokol (SSP) og adaptiv tastetryksforudsigelse. Komprimeringskodning udføres med [autozstd](https://crates.io/crates/autozstd) samt [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Serveren fortolker terminal-output som gittertilstand og transmitterer kun skærmdifferens-snapshots. Klienten konvergerer til et konsistent billede selv ved pakketab, roaming eller højlatens netværk.

## Ydeevne

${ ./bench/overview.md }

## Brug og grænseflade

```rust
//! Demonstrerer `SspHost`, fragmentssynkronisering til `SspClient`, skærmdifferens og lokal inputforudsigelse.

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

  // Klienten queuer tastetryk og udfører øjeblikkelig adaptiv forudsigelses-tilbagevisning på det lokale billedlag
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Fjer PTY viser karakterer tilbage og pakker SSP-komprimerede tilstandsfragmenter
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klienten rekonstruerer tilstandsfragmenter og konvergerer de bekræftede lokale forudsigelser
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

  // Koder inkrementelle tilstandsframer og afspejler dem lokalt, før ANSI-kontrollersekvenser genereres til at opdatere terminalen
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

### Terminalfortolkning og skærmgitter

- `VtParser::feed`: scanner kontinuerlige udskrivbare ASCII-segmenter samt CSI / OSC / SGR / DECRQM / Kitty-tastaturprotokol / `DECSCUSR`-cursorstil-sekvenser og opdaterer `Screen`; håndterer DEC-tab-tegnsett, `IRM`-indsætningsmode, tilpassede tabstops, grænsefastlåsning af `CUU`/`CUD` inden for rulleområder samt tilstande som `?5` omvendt video, `?1007` alternativ skærm og `?1048` cursorlagring.
- `Screen`: vedligeholder primær- og alternativbuffer samt rulleområder; hver `Cell` er fast på 8 byte, farver gemmes i en skærmfælles `StyleTable`, en 200×60-skærm bruger ca. 96 KiB.
- Grafemkluster: kombinerende diakritiske tegn, `U+200D` nulbreddeforbindelse, `U+FE0F` variationsmarkører og regionale flag forbliver intakte gennem fortolkning, differensberegning og ANSI-udvidning; rene tekstlinjer allokere ikke yderligere hukommelse.

### Tilstandsdifferens og terminalsekvensudvidning

- `encode_diff_to_vec` / `decode_apply_diff`: kodning/afkodning af inkrementelle framer med linjeniveau rensede områder og minimale rullehints.
- `render_ansi`: skriver direkte til `Vec<u8>`, udgiver kun minimal cursorpositionering, farveskift, delvis sletning og gentagne karakter `REP`-sekvenser; `DECSCNM` omvendt video og `?1007` alternativ skærm synkroniseres med den ydre terminal ved tilstandsændringer.

### Tilstandssynkroniseringsprotokol og inputforudsigelse

- `SspHost` / `SspClient`: tilbyder 8 ms fusionsvindue, linjehastighedsafhængig bagtrækning ved genudsendelse af frame-fragmenter, bekræftelseskonvergens og terminalsynkronisering af størrelse; under `DEC 2026` synkroniseret output aggregatores hele framer, og efter framerabud genudsendes fra bekræftede snapshots med højeste prioritet.
- `PredictionEngine`: understøtter fire tilstande: `Adaptive`, `Always`, `Never` og `Experimental`. Indsættelse og tilbagekald på linjeniveau forskyder tekst efter cursoren hel til højre eller venstre; linjer med brede tegn og grafemkluster forringes til overskrivning; nye tegn arver stil fra cellen til venstre, og den rigtige stil propageres først efter serverbekræftelse. Mismatch invaliderer kun den pågældende forudsigelsesslægt og senere slægter; adgangskodsfelter og ikke-visnings-scenarier bekræftes aldrig; forudsigelse lukkes ikke før bekræftelse (hysterese), ved langvarig mangle bekræftelse vises understreget hint om forsinkelse. `StatusBanner` kan vise genforbindelses- og svagt-netværkshintringer.

## Detaljeret ydeevnetest

${ ./bench/detail.md }
