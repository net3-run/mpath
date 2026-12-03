# Terminál-állapotgép, állapot-szinkronizáció és helyi előrejelzés

A `bbb-term` függőségmentes, külső I/O-mentes terminálmotor, amely VT500/xterm/OSC elemzőből, képernyő-differencia-algoritmusból, állapot szinkronizációs protokollból (SSP) és adaptív billentyű-előrejelzésből áll; a tömörítési kódolást [autozstd](https://crates.io/crates/autozstd) és [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) hivatkozással valósítja meg.

A kiszolgáló a terminál kimenetét rácsállapotra elemzi, és csak képernyő-differencia-snapshotokat továbbít; a kliens csomagvesztés, roaming vagy nagy késleltetésű hálózat esetén is egységes képre konvergál.

## Teljesítmény

${ ./bench/overview.md }

## Használat és interfész

```rust
//! A `SspHost` bemutatása, fragmens-szintű szinkronizáció a `SspClient` felé, képernyő-differencia és helyi bemenet-előrejelzés.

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

  // A kliens sorba állítja a billentyűket, és azonnal lokális képernyőrétegben adaptív előrejelzett visszajelzést ad
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // A távoli PTY visszajelzi a karaktereket, és SSP tömörített állapot-fragmenseket csomagol
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // A kliens újrakombinálja az állapot-fragmenseket, és konvergálja a megerősített helyi előrejelzéseket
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

  // Inkrementális állapot-kockák kódolása és helyi lejátszása, majd ANSI vezérlőszekvencia generálása a terminál frissítéséhez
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

### Termináelemzés és képernyőrács

- `VtParser::feed`: ASCII folytonos nyomtatható szegmenseket és CSI / OSC / SGR / DECRQM / Kitty billentyűzet-protokoll / `DECSCUSR` kurzor stílus szekvenciákat vizsgál, és frissíti a `Screen`-t; kezeli a DEC tabulázó karakterkészletet, az `IRM` beillesztési módot, a testreszabott tabulázóhelyeket, a görgetőzóna belüli `CUU`/`CUD` határok ragasztását, valamint a `?5` inverziós, a `?1007` váltakozó képernyős és a `?1048` kurzor mentési módot.
- `Screen`: karbantartja a fő és tartalék puffert valamint a görgetőterületet; minden `Cell` rögzített 8 bájtos, a színek képernyőnként megosztott `StyleTable`-be kerülnek, egy 200×60-as képernyő kb. 96 KiB-ot foglal.
- Grafémklaszterek: az összetett hangjelölés, a `U+200D` nulla szélességű összekötő, a `U+FE0F` változó jelző és a régió zászlók az elemzés, differenciamérés és ANSI renderelés során is egyben maradnak; a szövegsorokhoz nem fordít külön memóriát.

### Állapot-differencia és terminálszekvencia renderelés

- `encode_diff_to_vec` / `decode_apply_diff`: sor-szintű módosított területek és minimális görgetési jelek inkrementális kockáinak kódolása és dekódolása.
- `render_ansi`: közvetlenül `Vec<u8>`-be ír, kizárólag minimális kurzorpozicionálást, színváltást, helyi törlést és ismételt karakter `REP` szekvenciát ad ki; a `DECSCNM` inverzió és a `?1007` váltakozó képernyő a módváltozással szinkronizálódik a külső terminálba.

### Állapot szinkronizációs protokoll és bemenet-előrejelzés

- `SspHost` / `SspClient`: 8 ms-es ösztömörítő ablakot, backoff-alapú újraküldésű kocka-fragmenseket, megerősítési konvergenciát és terminálméret-szinkronizációt biztosít; a `DEC 2026` szinkron kimenet idején teljes kockákat aggregál, kockavesztés esetén először a megerősített snapshotból adja vissza.
- `PredictionEngine`: négy módot támogat: `Adaptive`, `Always`, `Never`, `Experimental`. A sor belső beillesztése és a backspace a kurzor utáni szöveget egészben jobbra vagy balra tolja; a széles karaktereket és grafémklaszterek tartalmazó sornál a feldolgozás fedőmódra egyszerűsödik. Az új karakter a bal oldali cella stílusát örököli, a valódi stílusa a kiszolgálói megerősítés után terjed el. A nem egyezés csak az adott és későbbi előrejelzési generációt érvényteleníti; jelszómező és más visszajelzés nélküli esetekben soha nem történik megerősítés. Megerősítés előtt az előrejelzés nem kapcsol ki (histerezia); ha a megerősítés elhúzódik, aláhúzással jelzi a torlást. A `StatusBanner` újrapcsolódási és gyenge hálózati figyelmeztető sávot renderel.

## Teljesítménymérés részletei

${ ./bench/detail.md }
