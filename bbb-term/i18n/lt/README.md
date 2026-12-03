# Terminalo būsena mašina, būsenos sinchronizavimas ir vietinis prognozavimas

`bbb-term` – nulinio veikimo laiko, be išorinės I/O terminalo variklis, sudarytas iš VT500/xterm/OSC analizatoriaus, ekrano skirtumų algoritmo, būsenos sinchronizavimo protokolo (SSP) ir adaptaraus klaviatūros įvedimo prognozavimo; suspaudimo kodavimui naudojami [autozstd](https://crates.io/crates/autozstd) ir [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Serverio pusė terminalo išvestį analizuoja į tinklelio būseną ir transliuoja tik ekrano skirtumo momentinių nuotraukų kadru; klientas net esant paketų praradimui, keliavimui tarp tinklų ar dideliam vėlinimui pasiekia vienodą vaizdą.

## Veikimas

${ ./bench/overview.md }

## Naudojimas ir sąsaja

```rust
//! Demonstruojamas „SspHost", fragmentinis sinchronizavimas į „SspClient", ekrano skirtumai ir vietinis įvedimo prognozavimas.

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

  // Klientas eilėje kaupia klavišus ir nedelsiant vietiniame vaizdo sluoksnyje atlieka adaptaraus prognozavimo atkartojimą
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Nutolusios PTY atkartojimo simboliai supakuojami į SSP suspausdami būsenos fragmentus
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klientas iš naujo surenka būsenos fragmentus ir konverguoja patvirtintus vietinius prognozes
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

  // Koduojamas pritaikomasis būsenos kadras ir atliekamas vietinis perkrovimas, tada generuojama ANSI kontrolės seka terminalui atnaujinti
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

### Terminalo analizavimas ir ekrano tinklelis

- `VtParser::feed`: skenuoja ASCII tiesioginius spausdinamus segmentus bei CSI / OSC / SGR / DECRQM / Kitty klaviatūros protokolo / `DECSCUSR` kursorio stiliaus sekas ir atnaujina `Screen`; apdorojami DEC tabuliacijos simbolių rinkiniai, `IRM` įterpimo režimas, ne standartinės tabuliacijos pozicijos, slenkamojoje zonoje `CUU`/`CUD` ribų suvaržymas, taip pat `?5` inversinis vaizdas, `?1007` alternatyvusis slenkamasis ekranas, `?1048` kursorio išsaugojimo ir kt. režimai.
- `Screen`: palaikomi pagrindinis ir alternatyvus buferiai bei slenkamosios zonos; kiekviena `Cell` lanka fiksuotai 8 baitų, spalvos saugomos ekrano bendrame `StyleTable` stende; 200×60 ekranui – apie 96 KiB.
- Grafemų klasteriai: sudėtiniai diakritiniai ženklai, `U+200D` nulio plojo jungiamasis simbolis, `U+FE0F` variacijos selektorius ir regionų vėliavos išlaiko vientisumą analizuojant, apskaičiuojant skirtumus ir atvaizduojant per ANSI; grynos tekstinės eilutės papildomos atminties nepriskiria.

### Būsenos skirtumai ir terminalo sekų atvaizdavimas

- `encode_diff_to_vec` / `decode_apply_diff`: eilės lygio nešvarios zonos ir minimalaus slenksmo perspėjimo pritaikomų kadrų kodavimas ir dekodavimas.
- `render_ansi`: tiesioginis įrašymas į `Vec<u8>`, išvedama tik minimali kursorio pozicija, spalvos perjungimas, lokalus išvalymas ir kartotinių simbolių `REP` seka; `DECSCNM` inversinis vaizdas bei `?1007` alternatyvusis slenkamasis ekranas pagal režimo pokyčius sinchronizuojami į išorinį terminalą.

### Būsenos sinchronizavimo protoklas ir įvedimo prognozavimas

- `SspHost` / `SspClient`: teikiama 8 ms sujungimo langas, pagal linijos greitį atsiliekantis perkartojimo kadrų fragmentavimas, patvirtinimo konvergencija ir terminalo dydžio sinchronizavimas; `DEC 2026` sinchronizuoto išvesties metu visa kadra sujungiama, po kadrų praradimo pirmenybė teikiama persiuntimui iš patvirtintos momentinės nuotraukos.
- `PredictionEngine`: palaikomi keturi režimai – `Adaptive`, `Always`, `Never`, `Experimental`. Eilės viduje įterpimas ir backspace perkelia visą tekstą po kursoriaus į dešinę arba į kairę; eilutėse su plačiais simboliais ir grafemų klasteriais degraduojama į perdengimą; nauji simboliai paveldi kairinio langelio stilių, tik patvirtinus serverio pusėje sklinda tikrasis stilius. Netaisyklingumas panaikina tik tą prognozės kartą ir vėlesnes; slaptažodžio laukų bei kitų be atkartojimo scenarijuose patvirtinimas niekada nevyksta; prieš patvirtinimą prognozavimas nenutraukiamas (histerezė), ilgiau nepatvirtinus rodoma brūkšnelių perspėjimas apie užtrūkimą. `StatusBanner` gali atvaizduoti perkonekcijos ir silpno tinklo perspėjimo juostą.

## Veikimo vertinimo detalės

${ ./bench/detail.md }
