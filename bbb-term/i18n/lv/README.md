# Termināļa stāvokļu mašīna, stāvokļa sinhronizācija un lokālā prognoze

`bbb-term` ir nulles izpildes laika, bez ārējo I/O termināļa dzinulis, ko veido VT500/xterm/OSC parseris, ekrāna atšķirību algoritms, stāvokļa sinhronizācijas protokols (SSP) un adaptīva taustiņu prognozēšana, izmantojot [autozstd](https://crates.io/crates/autozstd) un [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) saspiešanas kodēšanai.

Serveris terminala izvadi pārveido režģa stāvoklī, pārsūta tikai ekrāna diferencētos kadrus; klients pat paketes zudumos, pārlidojumos vai augstas aizkavēšanas tīklā konverģē uz saskaņotu attēlu.

## Veikums

${ ./bench/overview.md }

## Lietošana un interfeiss

```rust
//! Demonstrē `SspHost`, fragmentēto sinhronizāciju uz `SspClient`, ekrāna diferencēšanu un lokālo ievades prognozi.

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

  // Klients rindo taustiņus un uzreiz lokālajā attēla slānī veic adaptīvu prognozēt atgriezanos
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Tālo PTY atgriežas rakstzīmēs, iepakojot SSP saspiestus stāvokļa fragmentus
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klients pārkopoj stāvokļa fragmentus un konverģē apstiprinātās lokālās prognozes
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

  // Kodē inkrementālus stāvokļa kadus un atskaņo lokāli, pēc tam ģenerē ANSI kontroles secības termināļa atjaunināšanai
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

### Termināļa parsēšana un ekrāna režģis

- `VtParser::feed`: skenē ASCII nepārtrauktos drukājamās fragmentus un CSI / OSC / SGR / DECRQM / Kitty tastatūras protokolu / `DECSCUSR` kursora stila secības un atjaunina `Screen`; apstrādā DEC tabulatora rakstzīmju kopas, `IRM` iespiešanas režīmu, pielāgotas tabulatora pozīcijas, `CUU`/`CUD` robežu saspiešanu ritināšanas zonā, kā arī `?5` apgriezto, `?1007` pārmaiņas ritināšanas, `?1048` kursora saglabāšanas u.c. režīmus.
- `Screen`: uztur primāros un rezerves buferus un ritināšanas zonu; katra šūna `Cell` fiksēta 8 baitos, krāsas glabātas ekrānam kopīgā `StyleTable`, 200×60 ekrāns aptuveni 96 KiB.
- Grafeemu klasteris: kombinētie diakritiskie, `U+200D` nulles platumas savienotājs, `U+FE0F` variācijas selektors un reģiona karogi paliek veseli parsēšanā, diferencēšanā un ANSI renderēšanā; tīras teksta rindiņas neizveido papildu atmiņu.

### Stāvokļa atšķirības un termināļa secību renderēšana

- `encode_diff_to_vec` / `decode_apply_diff`: rindu līmeņa netīro apgriezumu un minimālo ritināšanas norāžu inkrementālo kadu kodēšana un atkodēšana.
- `render_ansi`: raksta tieši `Vec<u8>`, izdod tikai minimālu kursora novietošanu, krāsu pārslēgumu, lokālu dzēšanu un atkārtoto rakstzīmju `REP` secības; `DECSCNM` apgrieztie un `?1007` pārmaiņas ritināšanas sinhronizējas ar ārējo termināli, kad režīms mainās.

### Stāvokļa sinhronizācijas protokols un ievades prognoze

- `SspHost` / `SspClient`: sniedz 8 ms apvienošanas logu, ātrumam atbilstošu atkāpes pārsūtīšanas kadru fragmentus, apstiprinājuma konverģenci un termināļa izmēra sinhronizāciju; `DEC 2026` sinhronizētās izvades laikā apkopo pilnu kadru, kadru zudumā prioritāti dod apstiprinātam kadrējam.
- `PredictionEngine`: atbalsta četrus režīmus — `Adaptive`, `Always`, `Never`, `Experimental`. Rindas iekšā iespiešana un atpakaļgaita pārvieto tekstu aiz kursora pa labi vai pa kreisi, plašo rakstzīmu un grafeemu klasteru rindu atgriež segšanā; jauna rakstzīme pārmanto kreisās šūnas stilu, īstais stils izplatās tikai pēc servera apstiprinājuma. Kļūme atceļ tikai tās prognozes paaudzi un vēlākās; paroles lauki u.c. bezatgriešanas scenārijos apstiprinājums nekad nenotiek. Pirms apstiprinājuma prognoze netiek izslēgta (histerēze), ilgs apstiprinājuma gaidīšanas laiks

## Veikuma novērtējuma detalizācija

${ ./bench/detail.md }
