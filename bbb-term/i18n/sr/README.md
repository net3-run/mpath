# Terminalni automati stanja, sinhronizacija stanja i lokalna predikcija

`bbb-term` je terminalni engine bez runtime zavisnosti i bez spoljnjeg I/O-a, sastavljen od VT500/xterm/OSC parsera, algoritma za razliku ekrana, protokola za sinhronizaciju stanja (SSP) i adaptivne predikcije tastera, koristi [autozstd](https://crates.io/crates/autozstd) i [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) za kompresiju i kodiranje.

Server parsira izlaz terminala u mrežno stanje, prenosi isključivo diferencijalne snapshote ekrana, klijent u uslovima gubitka paketa, roaminga ili visoke latencije i dalje konverguje do konzistentnog prikaza.

## Performanse

${ ./bench/overview.md }

## Upotreba i interfejs

```rust
//! Demonstrira `SspHost`, fragmentnu sinhronizaciju do `SspClient`, razliku ekrana i lokalnu predikciju unosa.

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

  // Klijent stavlja pritiske tastera u red i odmah na lokalnom sloju prikaza radi adaptivnu predikciju eha
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Udaljeni PTY vraća eha karaktera, pakuje SSP kompresovane fragmente stanja
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klijent reasambluje fragmente stanja i konverguje potvrđene lokalne predikcije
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

  // Kodira inkrementalna okvira stanja i replojira ih lokalno, zatim generiše ANSI kontrolne sekvence za osvežavanje terminala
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

### Parsiranje terminala i mreža ekrana

- `VtParser::feed`: skenira ASCII kontinualne ispisive segmente i sekvence CSI / OSC / SGR / DECRQM / Kitty tastera protokola / `DECSCUSR` stil kursora i ažurira `Screen`; obrađuje DEC tabulatorni skup znakova, `IRM` insercijski mod, prilagođene tabulatorne pozicije, ograničenje granica `CUU`/`CUD` unutar skrolne zone, kao i modove `?5` inverzni video, `?1007` alternativni ekran, `?1048` čuvanje kursora.
- `Screen`: održava primarni i sekundarni buffer i skrolnu zonu; svaka ćelija `Cell` je fiksno 8 bajtova, boje se čuvaju u `StyleTable` podeljenoj po ekranu, ekran 200×60 zauzima oko 96 KiB.
- Grahemske klasteri: kombinovani fonetički simboli, `U+200D` zero-width joiner, `U+FE0F` varijanta selektora i regionalne zastavice ostaju netaknuti tokom parsiranja, računanja razlike i ANSI renderovanja, čiste tekstualne linije ne dodeljuju dodatnu memoriju.

### Razlika stanja i renderovanje terminalnih sekvenci

- `encode_diff_to_vec` / `decode_apply_diff`: kodiranje i dekodiranje inkrementalnih okvira za linijiski prljavi region i minimalni skrolni indikator.
- `render_ansi`: direktno piše u `Vec<u8>`, izlaže samo minimalne pozicije kursora, prebacivanje boja, lokalno brisanje i repeticiju karaktera `REP` sekvence; `DECSCNM` inverzni video i `?1007` alternativni ekran sinhronizovani su sa spoljnim terminalom pri promeni moda.

### Protokol sinhronizacije stanja i predikcija unosa

- `SspHost` / `SspClient`: obezbeđuje 8 ms spajajući prozor, fragmente okvira sa odustajanjem po brzini linije za ponovno slanje, potvrdu konvergencije i sinhronizaciju veličine terminala; tokom `DEC 2026` sinhronog izlaza agregira ceo okvir, nakon gubitka okvira prioritetno ponovo šalje iz potvrđenog snapshota.
- `PredictionEngine`: podržava četiri moda: `Adaptive`, `Always`, `Never`, `Experimental`. Linijski inserat i backspace pomeraju ceo tekst nakon kursora udesno ili ulevo, linije sa širokim karaktera i grahemske klasteri degradiraju u prekrivanje; novi karakter nasleđuje stil ćelije levo, server tek nakon potvrde propagira pravi stil. Neusklađenost poništava samo tu generaciju predikcije i kasnije generacije, scenariji bez eha kao što su polja za lozinku nikada se ne potvrđuju; pre potvrde predikcija se ne gasi (histereza), kod dugog čekanja potvrde koristi se podcrtavanje kao indikator kašnjenja. `StatusBanner` može renderovati trake za ponovno povezivanje i indikator slabog signala.

## Detalji testiranja performansi

${ ./bench/detail.md }
