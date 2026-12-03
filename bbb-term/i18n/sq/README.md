# Maşina e gjendjes së terminalit, sinkronizimi i gjendjes dhe parashikimi lokal

`bbb-term` është motor i terminalit me zero runtime dhe pa I/O të jashtëm, i përbërë nga analizuesit VT500/xterm/OSC, algoritmi i diferencës së ekranit, protokoll i sinkronizimit të gjendjes (SSP) dhe parashikim adaptiv i shtypjeve; përdor [autozstd](https://crates.io/crates/autozstd) dhe [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) për kodimin e komprimuar.

Ana e serverit e analizon daljen e terminalit si gjendje të rrjetës së ekranit, transmeton vetëm snapshote diferenciale të ekranit, dhe klienti konvergon drejt një ekrani të përbashkët edhe me humbje paketcash, roaming ose rrjete me vonesë të lartë.

## Performancë

${ ./bench/overview.md }

## Përdorim dhe ndërfaqe

```rust
//! Demonstron `SspHost`, sinkronizimin me fragmente te `SspClient`, diferencën e ekranit dhe parashikimin lokal të hyrjes.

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

  // Klienti vendos shtypjet në radhë dhe bën menjëherë parashikim adaptiv të rikthimit lokal në shtresën e ekranit
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY e largët rikthen karakteret, i paketon fragmentet e komprimuara SSP të gjendjes
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klienti i rikompozit fragmentet e gjendjes dhe konvergon parashikimet lokale të konfirmuara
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

  // Kodon kornizat incremental të gjendjes dhe i riprodhon lokalisht, pastaj gjeneron sekuenca kontrolli ANSI për azhurnimin e terminalit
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

### Analiza e terminalit dhe rrjeta e ekranit

- `VtParser::feed`: skanon segmentet e vazhdueshme të shtypshme ASCII dhe sekuenca CSI / OSC / SGR / DECRQM / protokoli i tastierës Kitty / stili i kursorit `DECSCUSR` dhe përditëson `Screen`; trajton koleksionin e karaktereve të DEC, modin e insert `IRM`, vendet e personalizuar të tab, kufijtë e `CUU`/`CUD` brenda zonës së rrotullimit, si dhe modet `?5` invers, `?1007` ekran i ndryshueshëm, `?1048` ruajtje kursori, etj.
- `Screen`: ruaj shtresat kryesore dhe alternative si dhe zonën e rrotullimit; çdo `Cell` është fiks 8 bajte, ngjyrat ruhen në `StyleTable` të përbashkët për ekran; ekran 200×60 rreth 96 KiB.
- Clusteret grafemore: diakritikat e bashkuara, `U+200D` bashkues me gjerësi zero, `U+FE0F` selektor variantesh dhe flamujt e zonave ruhen të paprekura në analizë, sasi diferencial dhe renderizim ANSI; rreshtat e vetëm teksti nuk alokojnë memorie shtesë.

### Diferenca e gjendjes dhe renderizimi i sekencave të terminalit

- `encode_diff_to_vec` / `decode_apply_diff`: kodim dhe shifrim i kornizave incremental me zona të ndotura në nivel rreshti dhe këshilla minimale rrotullimi.
- `render_ansi`: shkruan direkt në `Vec<u8>`, del vetëm pozicionimi minimal i kursorit, ndërrimi i ngjyrave, fshirja lokale dhe sekuenca `REP` karakteresh të përsëritur; `DECSCNM` invers dhe `?1007` ekran i ndryshueshëm sinkronizohen me ndryshimet e modit te terminali i jashtëm.

### Protokoll i sinkronizimit të gjendjes dhe parashikimi i hyrjes

- `SspHost` / `SspClient`: ofron dritare bashkimi 8 ms, fragmente kornizash me tërheqje rritore sipas shpejtësisë së linjës, konvergjencë me konfirmim dhe sinkronizim madhësie terminali; gjatë daljes sinkrone `DEC 2026` agregon kornizat e plota, kornizat e humbura prioritetojnë rikthimin nga snapshotet e konfirmuara.
- `PredictionEngine`: mbështet katër mode: `Adaptive`, `Always`, `Never`, `Experimental`. Vendosja dhe fshirja në rresht zhëvendëson të gjithë tekstin pas kursorit djathtas ose majtas; rreshtet me karaktere të gjera dhe clusteret grafemore degradohen në mbulesë; karakteri i ri trashëgon stilin nga qeliza e majtë, stili i vërtetë propagohet pas konfirmimit të serverit. Mbarështjella anulohet vetëm për atë gjeneratë parashikimi dhe ato më të vona; kutitë e fjalëkalimeve dhe skenat pa rikthim nuk konfirmohen kurrë; para konfirmimit parashikimi nuk mbyllet (histerozë), pas kohë të gjatë pa konfirmim shfaqet nënvijëz si tregues i rëngut. `StatusBanner` mund të renderizojë shtresat e rikthimit të lidhjes dhe të rrjetave të dobëta.

## Detajet e vlerësimit të performancës

${ ./bench/detail.md }
