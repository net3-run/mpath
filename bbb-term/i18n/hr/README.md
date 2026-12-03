# Stanje terminalnog automata, sinhronizacija stanja i lokalna predikcija

`bbb-term` je terminalni engine bez runtime ovisnosti i bez vanjskog I/O-a, sastavljen od VT500/xterm/OSC analizera, algoritma razlike ekrana, protokola sinhronizacije stanja (SSP) i adaptivne predikcije tipki; koristi [autozstd](https://crates.io/crates/autozstd) i [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) za kompresijsko kodiranje.

Server razlaže izlaz terminala u stanje rešetke, prenosi samo snimke razlike ekrana, a klijent konvergira prema dosljednoj slici čak i u mrežama s gubitkom paketa, roamingom ili visokom latencijom.

## Performans

${ ./bench/overview.md }

## Uporaba i sučelje

```rust
//! Demo `SspHost`a, sinhronizacije po fragmanima na `SspClient`u, razlike ekrana i lokalne predikcije ulaza.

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

  // Klijent stavlja tipke u red i odmah izvodi adaptivnu predikciju odjeka na lokalnom sloju prikaza
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Udaljeni PTY ponavlja znakove, pakira SSP komprimirane fragmente stanja
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klijent sastavlja fragmente stanja i konvergira potvrđene lokalne predikcije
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

  // Kodira inkrementalne okvire stanja i lokalno ih reproducira, zatim generira ANSI upravljačke sekvence za osvježenje terminala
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

### Analiza terminala i rešetka ekrana

- `VtParser::feed`: skenira ASCII kontinuirane tiskive segmente te sekvence CSI / OSC / SGR / DECRQM / Kitty tipkovnički protokol / `DECSCUSR` stil kursora i ažurira `Screen`; obrađuje DEC tablerne znakove, `IRM` ubodni režim, prilagođene tablerne pozicije, ograničavanje rubova `CUU`/`CUD` unutar zona pomicanja, te režime `?5` inverzni prikaz, `?1007` alternativni ekran, `?1048` spremanje kursora.
- `Screen`: održava primarne i sekundarne bufere te zone pomicanja; svaka `Cell` je fiksno 8 bajtova, boje se čuvaju u po-ekranski dijeljenoj `StyleTable`, ekran 200×60 iznosi oko 96 KiB.
- Grafemski klasteri: kombinacijske diakritike, `U+200D` nulni konektiv, `U+FE0F` varijacijski selektor i regionalne zastavice ostaju intaktni tijekom analize, računanja razlike i ANSI renderiranja; čisti tekstualni retci ne dodjeljuju dodatnu memoriju.

### Razlike stanja i renderiranje terminalnih sekvenci

- `encode_diff_to_vec` / `decode_apply_diff`: enkodiranje i dekodiranje inkremenatalnih okvira s retkovnim prljavim regijama i minimalnim pokazateljima pomicanja.
- `render_ansi`: piše izravno u `Vec<u8>`, izlaže samo minimalno pozicioniranje kursora, prebacivanje boja, djelomično brisanje i sekvence ponovljenih znakova `REP`; `DECSCNM` inverzni prikaz i `?1007` alternativni ekran sinhroniziraju se s vanjskim terminalom pri promjeni režima.

### Protokol sinhronizacije stanja i predikcija ulaza

- `SspHost` / `SspClient`: osigurava spojni prozor od 8 ms, fragmentaciju okvira s povratnim slanjem po brzi linije, konvergenciju potvrda i sinhronizaciju veličine terminala; tijekom sinhronog izlaza `DEC 2026` agregira cijele okvire, a nakon gubitka okvira prioritetno ponovno šalje iz potvrđenih snimaka.
- `PredictionEngine`: podržava četiri režima: `Adaptive`, `Always`, `Never`, `Experimental`. Unutarnje ubacivanje i backspace pomaknu cijeli tekst nakon kursora udesno ili ulijevo; retci s širokim znakovima i grafemskim klasterima degradiraju se u prepisivanje; novi znakovi nasljeđuju stil lijevog ćelije, a nakon serverne potvrde šire se stvarni stilovi. Nesklad poništava samo tu generaciju predikcije i sve kasnije; scenariji bez odjeka poput polja lozinke nikad se ne potvrde; predikcija se ne zatvara prije potvrde (histereza), a kod dugog nepotvrđenja crta ispod upozorava na zastoje. `StatusBanner` može iscrtati trake upozorenja za ponovno povezivanje i slabu mrežu.

## Detalji mjerenja performansi

${ ./bench/detail.md }
