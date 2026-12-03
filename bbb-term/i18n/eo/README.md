# Maŝino de terminala stato, stata sinkronigo kaj loka prognozo

`bbb-term` estas terminala inĝeno sen runtime-dependoj kaj eksteraj I/O, konsistanta el VT500/xterm/OSC analizilo, ekranka difereca algoritmo, stata sinkroniga protokolo (SSP) kaj adapta klavprognozo, uzante [autozstd](https://crates.io/crates/autozstd) kaj [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) por kompresa kodado.

La servila flanko analizas terminalan eldonon al krada stato kaj transdonas nur ekranskizojn de diferoj; la kliento povas konverĝi al kongrua bildo eĉ ĉe perdo de paketoj, romingado aŭ en alta-latecaj retoj.

## Presto

${ ./bench/overview.md }

## Uzado kaj interfaĵo

```rust
//! Demonstras `SspHost`, fragmentitan sinkronigon al `SspClient`, ekranskizojn de diferoj kaj lokan enirprognozon.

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

  // La kliento metas klavojn en vico kaj tuj faras adaptan prognozan ekhon en la loka bildoskatolo
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // La fora PTY ekkronas signojn, pakas SSP-kompressitajn statajn fragmentojn
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // La kliento regrupas la statajn fragmentojn kaj konverĝas la konfirmitajn lokajn prognozojn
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

  // Kodas inkrementajn statkadrojn kaj lokaj ilin repelas, poste generas ANSI-regatajn sekvencojn por ĝisdatigi la terminalon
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

### Terminala analizo kaj ekranka krado

- `VtParser::feed`: skanadas ASCII-ajn daŭrajn presindeblajn sekvojn kaj la sekvencojn CSI / OSC / SGR / DECRQM / Kitty-klavaturan protokolon / `DECSCUSR` kursorstilan sekvencon, kaj ĝisdatigas `Screen`; traktas DEC-tabulatoran signaron, `IRM` enmetan reĝimon, personigitajn tabulpozojn, `CUU`/`CUD` liman premadon ene de la rula zono, kaj reĝimojn kiel `?5` inversa bildo, `?1007` anstataŭiga ekranko, `?1048` kursora stokado ktp.
- `Screen`: prizorgas ĉefan kaj rezervan buferon kaj rulan zonon; ĉiu `Cell` estas fikse 8 bajtoj, koloroj estas konservitaj en `StyleTable` komuna per ekranko, ekranko de 200×60 estas proksimume 96 KiB.
- Grafeemaj amasoj: kunmetaj diakritikoj, `U+200D` nul-larĝa kunligilo, `U+FE0F` variaĵselektilo kaj regionaj indikiloj restas intaktaj dum analizo, diferoj kaj ANSI-renderado; puraj tekstaj linioj ne asignas pluan memoron.

### Stataj diferencoj kaj terminalaj sekvencaj renderoj

- `encode_diff_to_vec` / `decode_apply_diff`: kodado kaj malkodado de inkrementaj kadroj por liniaj malpuraj zonoj kaj minimumaj rulaj indikoj.
- `render_ansi`: skribas rekte en `Vec<u8>`, eldonante nur minimuman kursoran lokigon, kolorŝanĝojn, lokajn forviŝojn kaj ripeteblajn signojn `REP`; `DECSCNM` inversa bildo kaj `?1007` anstataŭiga ekranko sinkroniĝas al la ekstera terminalo laŭ reĝimŝanĝoj.

### Stata sinkroniga protokolo kaj enira prognozo

- `SspHost` / `SspClient`: provizas 8 ms-ajn kunfandajn fenestrojn, laŭ linia vituo recedajn resendajn kadrajn fragmentojn, konfirman konverĝon kaj terminalan grandecon sinkroniĝintan; dum `DEC 2026` sinkroniga eldono, integrajn kadrojn kunfandas; post kadro-perdo, priorite resendas de konfirmitaj skizoj.
- `PredictionEngine`: subtenas kvar reĝimojn `Adaptive`, `Always`, `Never`, `Experimental`. Interna enmeto kaj forviŝo movas la tekston post la kursoro dekstren aŭ maldekstren, larĝaj signoj kaj grafeemaj amasoj degeneras al kovrado; novaj signoj heredas la stilon de la maldekstra ĉelo, post servila konfirmaĵo la reala stilo disĵetas. Miskonkordo nur nuligas tiun prognozan generacion kaj poste venantajn; sen-ekhoaj scenoj kiel pasvortaj kampoj neniam konfirmas; antaŭ konfirmaĵo la prognozo restas malferma (histeresio), longa nekonfirmaĵo uzas substrekon por indiki malfluon. `StatusBanner` povas renderi reklamajn kaj malfort-retpaĝajn avizaj barojn.

## Presto-atestoj detale

${ ./bench/detail.md }
