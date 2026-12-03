# Terminalstatmaskin, statssynkronisering og lokal forutsaging

`bbb-term` er ein terminalmotor utan runtimekostnadar og utan eksterne I/O, samansett av ein VT500/xterm/OSC-parsar, skjermdifferansealgoritmar, ein statssynkroniseringsprotokol (SSP) og adaptiv tastforutsaging, og brukar [autozstd](https://crates.io/crates/autozstd) og [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) for komprimeringskoding.

Tenenestemaskinen parsar terminalutskrifta til ein rutenettstilstand og sender berre skjermdifferansebilete, slik at klientsida kan konvergere til eit konsistent bilete sjølv ved pakktap, roaming eller nettverk med høg forsinkelse.

## Ytse

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Viser fram `SspHost`, fragmentdistribusjon til `SspClient`, skjermdifferanse og lokal inndataforutsaging.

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

  // Klientsida køar tastetrykk og gjer umiddelbar adaptiv forutsagingsecho på det lokale skjermlaget
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Fjerntliggjande PTY ekkoar teikn og pakkar SSP-komprimerte tilstandsfragment
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klientsida samansett tilstandsfragment og konvergerer stadfaste lokale forutsagingar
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

  // Koder inkrementelle tilstandsrammar og spelar dei opp lokalt, deretter genererer ANSI-styrerøkkjar for å friske opp terminalen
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

### Terminalparsing og skjermrutenett

- `VtParser::feed`: skannar samanhengande ASCII-printbare segment og CSI / OSC / SGR / DECRQM / Kitty tastaturprotokol / `DECSCUSR`-kurserstilrøkkjar og oppdaterer `Screen`; handterer DEC-tabulator-teiknsett, `IRM` setningsmodus, eigne tabulatorstopp, `CUU`/`CUD`-grenseklemming innan rullingsregionar, samt modusar som `?5` invertert video, `?1007` alternativa skjermmønster og `?1048` kurserlagring.
- `Screen`: vedlikeheld primær- og sekundærbuff med rullingsregionar; kvar `Cell` er fast 8 byte, fargar lagre i ein skjermdelt `StyleTable`, eit 200×60-skjermrutenett krev om lag 96 KiB.
- Teikenklustrar: kombinerte diakritikk, `U+200D` nullbreiddebinding, `U+FE0F` variantveljarar og regionflagg held heilskapen sin under parsing, differanseberekning og ANSI-rendering; rene tekstrekkjer tildeiknar ikkje ekstra minne.

### Tilstandsdifferanse og rendering av terminalrøkkjar

- `encode_diff_to_vec` / `decode_apply_diff`: radnivå skitne regionar og minimale rullingstips for koding og avkoding av inkrementelle rammar.
- `render_ansi`: skriv direkte til `Vec<u8>`, gjev berre minimale kurserposisjoneringar, fargeskiftingar, lokale slettingar og `REP`-røkkjar for gjentekne teikn; `DECSCNM` invertert video og `?1007` alternativa skjermmønster synkroniserast til den ytre terminalen ved modusendring.

### Statssynkroniseringsprotokol og inndataforutsaging

- `SspHost` / `SspClient`: gjev 8 ms samanslåingsvindue, bakhalds-gjensending av ramme-fragment ved linjehastigheit, stadfestingskonvergens og terminalstorleikssynkronisering; under `DEC 2026`-synkronisert utskrift samlast heile rammar, og ved rammetak prioriterast gjensending frå stadfesta bilete.
- `PredictionEngine`: støttar fire modusar: `Adaptive`, `Always`, `Never`, `Experimental`. Innsetjing i raden og bakstraff skyver heile teksten etter kursaren til høgre eller venstre; breie teikn og teikenklustrar-radar degredar til overskriving; nye teikn arvar stilen frå cellen til venstre, sanne stilane spreiest etter tenenestestadfesting. Feilmatch avseier berre den aktuelle forutsingsgenerasjonen og seinare generasjonar; passordfelt m.m. utan ekko blir aldri stadfesta; før stadfesting vert ikkje forutsaginga lukka (hysterese), og ved langvarig mangel på stadfesting visst understrek for å signalisere seining. `StatusBanner` kan gjenge gjenkoplings- og svakt-nett-merknadsstaur.

## Detaljar for ytsestest

${ ./bench/detail.md }
