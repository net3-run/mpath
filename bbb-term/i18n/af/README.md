# Terminaal-toestandaautomate, toestandsinkronisasie en plaaslike voorspelling

`bbb-term` is 'n nul-runtime, eksterne I/O-vrye terminaal-enjin, saamgestel uit 'n VT500/xterm/OSC-ontleder, skerm-differensiaaalgoritme, toestandsinkronisasieprotokol (SSP) en aanpaslike sleutelvoorspelling, wat [autozstd](https://crates.io/crates/autozstd) en [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) vir kompressiekodering gebruik.

Die bediener ontled die terminaal-uitvoer na 'n rooster-toestand en oordra slegs skerm-dif-sknappe; die kliënt konvergeer na 'n konsekwente beeld selfs by pakketverlies, netwerkring of hoë-latensie-netwerke.

## Prestasie

${ ./bench/overview.md }

## Gebruik en koppelvlak

```rust
//! Demonsreer `SspHost`, fragment-sinkronisasie na `SspClient`, skerm-differensiaal en plaaslike invoer-voorspelling.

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

  // Kliënt rangskik sleutels en doen onmiddellik 'n aanpaslike voorspellings-weergawe op die plaaslike beeldlaag
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Ver PTY herhaal karakters en pak SSP-gekomprimeerde toestandfragmente
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Kliënt herkonstrueer toestandfragmente en konvergeer bevestigde plaaslike voorspellings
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

  // Kodeer inkrementele toestandsraamies en speel lokaal terug, genereer daarna ANSI-beheersequensies om die terminaal te verfris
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

### Terminaal-ontleding en skemrooster

- `VtParser::feed`: skansion van ASCII-aaneenvolgbare drukbare segmente en CSI / OSC / SGR / DECRQM / Kitty-sleutelbordprotokol / `DECSCUSR`-cursorstyl-sequensies en hersien `Screen`; hanteer DEC-tabeltekenstelle, `IRM`-invoegmodus, aangepaste tabelposisies, `CUU`/`CUD`-grensklem binne skroolareas, asook `?5`-omgekeerde video, `?1007`-wisselrolskerm en `?1048`-cursorstoor-ens. modusse.
- `Screen`: handhaaf primêre en sekondêre buffers en skroolareas; elke `Cell` is vas 8 byte, kleure word in 'n per-skermedeelde `StyleTable` gestoor; 'n 200×60-skerf is ongeveer 96 KiB.
- Grafemklusters: kombinasietekens, `U+200D` nulwydte-koppeling, `U+FE0F` variasieverkieser en streekvlaggies bly intak tydens ontleding, differensiaal en ANSI-weergawe; suiwer-tekslyne verseël nie bykomende geheue nie.

### Toestandsverskille en terminaal-sequensieweergawe

- `encode_diff_to_vec` / `decode_apply_diff`: kodering/enkodering van inkrementele raamies met lyn-vige gebiede en minimale skrool-aanwysings.
- `render_ansi`: skryf direk na `Vec<u8>` en genereer slegs minimale cursorposisionering, kleurwissels, plaaslike uitwissing en herhalde-karakters `REP`-sequensies; `DECSCNM`-omgekeerde video en `?1007`-wisselrolskerm word by modusveranderings na die buite-terminaal gesinchroniseer.

### Toestandsinkronisasieprotokol en invoer-voorspelling

- `SspHost` / `SspClient`: bied 'n 8 ms samevoegvenster, lyntempo-afstel-herstuur-fragmentasie, bevestigde konvergensie en terminaalgrootte-sinkronisasie; tydens `DEC 2026` gesinchroniseerde uitvoer word volledige raamies geaggregeer, en na raampieverlies word voorkeur gegee om van bevestigde sknapps te herstuur.
- `PredictionEngine`: ondersteun vier modusse: `Adaptive`, `Always`, `Never` en `Experimental`. In-lyn invoeging en backspace skuif teks regs van die cursor heel regs of links; lyne met breë karakters of grafemklusters degradeer na oorleg; nuwe karakters erf die linker-selstyl en die bediener bevestig dit eers voordat die werklike styl versprei word. Ontkoppeling ontken slegs daardie voorspellingsgenerasie en latere generasies; wagveldskomme sonder weergawe word nooit bevestig nie; voor bevestiging word voorspelling nie afgesluit nie (histerese), en ná 'n lang bevestigingsvertraging word 'n onderstreping gebruik om stakkerings aan te dui. `StatusBanner` kan herkoppel- en swaknetwerk-aanwysings weergawe.

## Prestasiestoetse besonderhede

${ ./bench/detail.md }
