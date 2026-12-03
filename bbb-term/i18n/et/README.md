# Terminaali olekumasin, oleksünkroniseerimine ja kohalik ennustamine

`bbb-term` on nullajastuseta, ilma väliste I/O-ta terminaali mootor, mis koosneb VT500/xterm/OSC parsetjast, ekraanierinalgoritmist, oleksünkroniseerimisprotokol (SSP) ja kohanevast klahv ennustajast; kompressiooni ja kodeerimise jaoks kasutab [autozstd](https://crates.io/crates/autozstd) ning [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) pakke.

Serverpool parsib terminaali väljundi ruudustiku olekuks ja edastab ainult ekraani diferentseeritud pilte; kliendipool suudab ka kaotuste, roamingu või kõrge latentsusega võrgus saavutada sünkroonse pildi.

## Jõudmus

${ ./bench/overview.md }

## Kasutamine ja liidesed

```rust
//! Kuvab `SspHosti`, fragmentse sünkroniseerimise `SspClientile`, ekraanidiferentseerimise ja kohaliku sisendi ennustuse.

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

  // Kliendipool seab klahvivajutused järjekorda ning teeb koheselt kohalikul pildikihtil kohandatud ennustuse tagasilülituse
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Kaug-PTY lülitab sümboleid tagasi ning pakib kokku SSP kompressiooniga olekufragmente
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Kliendipool taastab olekufragmente ning konvergeerib kinnitatud kohaliku ennustuse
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

  // Kodeerib inkrementaalsed olekukaadrid ja taasesitab need kohalikult, seejärel genereerib ANSI juhtimisjärjestusi terminaaali värskendamiseks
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

### Terminaali parsimine ja ekraaniruudustik

- `VtParser::feed`: skaneerib ASCII järjestikused trükitavad segmendid ning CSI / OSC / SGR / DECRQM / Kitty klaviatuuri protokoli / `DECSCUSR` kursori stiili järjestused, uuendades `Screen`i; käsitleb DEC tabuleerimise tähemikku, `IRM` sisestusrežiimi, kohandatud tabuleerimisasemeid, kerimispiirkonna sisesed `CUU`/`CUD` piiri piiramised ning režiimid nagu `?5` pöördrežiim, `?1007` alternatiivne ekraanibufreer ja `?1048` kursori salveerimine.
- `Screen`: haldab peamis- ja varubufreid ning kerimispiirkonda; iga `Cell` on fikseeritult 8 baiti, värvid salvestatakse ekraani kohta jagatud `StyleTable`isse, 200×60 ekraan on umbes 96 KiB.
- Grüfeemikobar: kombineeritud häälimärgid, `U+200D` nulllaiuse side, `U+FE0F` variandi selektor ja piirkonna lipud jäävad parsimisel, diferentseerimisel ja ANSI renderdamisel terviks; puhas tekstirida ei eralda lisa määramisruumi.

### Olekudiferentseerimine ja terminaaljärjestuste renderdamine

- `encode_diff_to_vec` / `decode_apply_diff`: ridade tasemel mustade alade ja minimaalse kerimishiinide inkrementaalsete kaadrite kodeerimine ja dekodeerimine.
- `render_ansi`: kirjutab otse `Vec<u8>`-i, väljastades ainult minimaalseid kursori positsioneerimise, värvilülituste, osalise kustutamise ja korduvate tähemärkide `REP` järjestusi; `DECSCNM` pöördrežiim ja `?1007` alternatiivne ekraanibufreer sünkroniseeritakse režiimimuutuste korral väljamisele terminalile.

### Oleksünkroniseerimisprotokol ja sisendi ennustamine

- `SspHost` / `SspClient`: pakub 8 ms ühendusakna, joonel kiirusel taanduvate taaskatete kaadrite fragmente, kinnituse konvergentsi ja terminaali suuruse sünkroniseerimist; `DEC 2026` sünkroonse väljundiga perioodil kombineeritakse täiskaadrit, kaadrite kaotuse korral eelistatakse taaskatet kinnitatud pildist.
- `PredictionEngine`: toetab neli režiimi: `Adaptive`, `Always`, `Never` ja `Experimental`. Rida seesne sisestamine ja tagasilükkamine nihutavad kursori järgnevat teksti tervikuna paremale või vasakule; ridad, kus esineb laiad tähemärgid ja grüfeemikobared, taanduvad katvusele; uus tähemärk pärib vasaku lahtri stiili, serveri kinnituse järel levitatakse tegelik stiil. Mittemääramine kehtistab ainult selle ennustuse põlvkonna ja hilisemad põlvkonnad; paroolivälja ja muude tagasilülituseta stsenaariumide korral kinnitust ei toimu; kinnituse eelne ennustamist ei peatata (hüsterees), pikema kinnitamata olemise korral näidatakse alajoonedega seiskumise hoiatust. `StatusBanner` suudab kuvada ühenduse taastamise ja nõrga võrgu hoiatuse riba.

## Jõudmusmeetmete üksikasjad

${ ./bench/detail.md }
