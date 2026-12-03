# Terminalstatemachine, statessynchronisatie en lokale voorspelling

`bbb-term` is een terminalengine met nul-runtime en geen externe I/O, opgebouwd uit een VT500/xterm/OSC-ontleder, een schermverschilalgoritme, een statessynchronisatieprotocol (SSP) en adaptieve toetsvoorspelling, met compressie-encoding via [autozstd](https://crates.io/crates/autozstd) en [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

De server ontleder de terminaloutput naar een roosterstatus en verzendt uitsluitend schermverschil-opnames; de client convergeert naar een consistente weergave, zelfs bij packetverlies, roaming of netwerken met hoge latentie.

## Prestatie

${ ./bench/overview.md }

## Gebruik en interfaces

```rust
//! Demonstratie van `SspHost`, gesnippelde synchronisatie naar `SspClient`, schermverschil en lokale invoervooruitschiving.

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

  // De client wikkelt toetsen uit en toont onmiddellijk adaptieve voorspellings-echo op de lokale beeldlaag
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // De afgelegen PTY echoot tekens en verpakt gecomprimeerde SSP-statusfragmenten
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // De client hersamelt de statusfragmenten en convergeert de bevestigde lokale voorspellingen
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

  // Codeer incrementele statusframes en speel ze lokaal af; genereer ANSI-besturingssequenties om de terminal te verversen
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

### Terminalontleding en schermrooster

- `VtParser::feed`: scant aaneensluitende ASCII-drukbare segmenten en CSI / OSC / SGR / DECRQM / Kitty-toetsenbordprotocol / `DECSCUSR`-cursorstijl-sequenties en werkt `Screen` bij; verwerkt het DEC-tab-tekenenset, `IRM`-invoegmodus, aangepaste tabposities, `CUU`/`CUD`-grenschamping binnen scrollgebieden, alsook modi zoals `?5` negatief, `?1007` alternatief scherm en `?1048` cursorbewaren.
- `Screen`: onderhoudt primair- en secundairbuffer en scrollgebied; elke `Cell` is vast 8 bytes, kleuren worden opgeslagen in een per scherm gedeelde `StyleTable`; een scherm van 200×60 bedraagt ca. 96 KiB.
- Grafemeclusteren: samengestelde diacritici, `U+200D` nulbreedte-koppeling, `U+FE0F` variantenselctor en regionale vlaggen blijven intact bij ontleding, diff-berekening en ANSI-weergave; puur tekstrijen reserveren geen extra geheugen.

### Statafdifferentie en terminalsequentieweergave

- `encode_diff_to_vec` / `decode_apply_diff`: codering en decodering van incrementele frames op basis van rij-niveau vervuilde regio's en minimale scroll-aanwijzingen.
- `render_ansi`: schrijft rechtstreeks naar `Vec<u8>`, geeft uitsluitend minimale cursorpositie, kleurschakeling, lokale wissen en herhalende `REP`-tekensequenties uit; `DECSCNM` negatief en `?1007` alternatief scherm worden bij modewijziging gesynchroniseerd met de omkaderende terminal.

### Statessynchronisatieprotocol en invoervoorspelling

- `SspHost` / `SspClient`: biedt een 8 ms samenvoegvenster, fragmentaire frames met teruggaand hertransmissie op lijnsnelheid, bevestigingsconvergentie en terminalgroottesynchronisatie; tijdens `DEC 2026` gesynchroniseerde output worden hele frames geaggregeerd; na frameverlies wordt bij voorkeur hertransmitteerd vanuit een bevestigd snapshot.
- `PredictionEngine`: ondersteunt vier modi: `Adaptive`, `Always`, `Never` en `Experimental`. Invoeging en backspace binnen een rij verschuiven de tekst achter de cursor als geheel naar rechts of links; rijen met brede tekens of grafemeclusteren degenereren naar overschrijving; nieuwe tekens erven de stijl van de linkercel en pas na serverbevestiging wordt de daadwerkelijke stijl verspreid. Een mismatch schakelt alleen die voorspellingsgeneratie en latere generaties uit; in scènes zonder echo, zoals een wachtwoordveld, wordt nooit bevestigd; voorspelling wordt vóór bevestiging niet afgesloten (hysteresis) en bij langdurige non-bevestiging geeft een underscore-animatie de vertraging aan. `StatusBanner` kan herverbindings- en zwakke-netwerkbanners renderen.

## Prestatie-evaluatiedetails

${ ./bench/detail.md }
