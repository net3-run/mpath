# Terminal tilstandsmaskin, tilstandssynkronisering og lokal forutsigelse

`bbb-term` er en terminalmotor med null kjørstid og ingen eksterne I/O, bestående av en VT500/xterm/OSC-parser, skjermdiff-algoritme, tilstandssynkroniseringsprotokoll (SSP) og adaptiv tastetrykkforutsigelse, og bruker [autozstd](https://crates.io/crates/autozstd) og [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) for komprimeringskoding.

Serveren parser terminalutdata til rutetilstand og sender kun skjermdiff-snapshots; klienten konvergerer til en konsistent visning selv ved pakketap, roaming eller nettverk med høy latens.

## Ytelse

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demo av `SspHost`, fragmentert synkronisering til `SspClient`, skjermdiff og lokal inndataforutsigelse.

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

  // Klienten puffer tastetrykk og utfører umiddelbar adaptiv forutsigelseseffekt på lokal bilag
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Fjernt PTY ekko karakterer, pakker SSP-komprimerte tilstandsfragmenter
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klienten rekonstruerer tilstandsfragmenter og konvergerer bekreftede lokale forutsigelser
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

  // Koder inkrementelle tilstandsrammer og avspiller lokalt, deretter genererer ANSI-kommandosekvenser for oppdatering av terminal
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

### Terminalanalyse og skjermrute

- `VtParser::feed`: skanner sammenhengende skrivbare ASCII-sekvenser og CSI / OSC / SGR / DECRQM / Kitty tastaturregime / `DECSCUSR` markørstil-sekvenser og oppdaterer `Screen`; håndterer DEC tabulator tegnsett, `IRM` innskrivmodus, egne tabulatorposisjoner, `CUU`/`CUD` grenseklemming innenfor rulleområde, samt modus som `?5` inversjon, `?1007` alternativ rulling og `?1048` markør lagring.
- `Screen`: vedlikeholder primær- og sekundærbuffer samt rulleområde; hver `Cell` er fast 8 byte, fargelagres i en per skjerm delt `StyleTable`, en 200×60-skjerm krever ca. 96 KiB.
- Grafemkluster: sammensatte diakritiske tegn, `U+200D` nullbreddebinding, `U+FE0F` variantskriver og regionale flagg forblir intakte gjennom analyse, diff-kalkyl og ANSI-rendering; ren tekstlinje allokere ikke ekstra minne.

### Tilstandsvariasjon og terminalsekvens-rendering

- `encode_diff_to_vec` / `decode_apply_diff`: koding og dekoding av inkrementelle ramer med linjebaserte skitteområder og minimal rulletilbakekobling.
- `render_ansi`: skriver direkte til `Vec<u8>`, produserer kun minimal markørplassering, fargeskift, lokalt sletting og gjentatte karakter `REP`-sekvenser; `DECSCNM` inversjon og `?1007` alternativ rulling synkroniseres til ytre terminal ved modusendring.

### Tilstandssynkroniseringsprotokoll og inndataforutsigelse

- `SspHost` / `SspClient`: tilbyr 8 ms sammenvindu, ramme-fragmenter med tilbakevekking ved linjehastighet for omSending, bekreftelseskonnvergens og terminalstørrellessynkronisering; under `DEC 2026` synkronisert utdata aggregeres hele ramer, og etter rammeforring gis prioritert omSending fra bekreftede snapshots.
- `PredictionEngine`: støtter fire moduser: `Adaptive`, `Always`, `Never` og `Experimental`. Innsetting og backspace i linjen flytter teksten etter markøren i sin helhet til høyre eller venstre; linjer med brede tegn og grafemkluster degraderes til dekking; nye tegn arver stilen fra cellen til venstre, og den faktiske stilen propageres først etter serverbekreftelse. Avvik ugyldiggjør kun gjeldende forutsigelsesgenerasjon og senere generasjoner; passordfelt og andre situasjoner uten ekko blir aldri bekreftet; forutsigelse stenges ikke før bekreftelse (hysterese), og ved lang tid uten bekreftelse vises en understrek som indikator på stuss. `StatusBanner` kan rendre et banner for gjenforbindelse og svakt nettverk.

## Ytelsevurdering – detaljer

${ ./bench/detail.md }
