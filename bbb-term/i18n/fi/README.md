# Päänäytön tilakone, tilasynkronointi ja paikallinen ennustaminen

`bbb-term` on nollakustannuksinen, ilman ulkoista I/O:a toimiva päänäyttömoottori, joka koostuu VT500/xterm/OSC-parserista, ruudun eroalgoritmista, tilasynkronointiprotokollasta (SSP) ja sopeutuvasta näppäintoimintojen ennustamisesta. Pakkauksen ja koodauksen hoitavat [autozstd](https://crates.io/crates/autozstd) ja [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Palvelinpuoli jäsentelee terminaalitulosteen ruudukon tilaksi ja siirtää ainoastaan ruudun eriokaappaukset; asiakaspuoli konvergoi yhdenmukaiseen kuvaan myös pakkahävikin, roaming-tilanteen tai korkean viiveen verkon kulkemisen aikana.

## Suorituskyky

${ ./bench/overview.md }

## Käyttö ja rajapinnat

```rust
//! Esimerkki: `SspHost`, siirtojen synkronointi `SspClient`iin, ruudun erot ja paikallinen syöttöennustus.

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

  // Asiakaspuoli jonoittaa näppäinpainallukset ja suorittaa välittömästi paikallisella kuvasokerollaan sopeutuvan ennustavan kaiutteen
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Etä-PTY:llä kaitteista merkkejä, pakataan SSP-pakattuun tilasiirtoon
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Asiakaspuoli palauttaa tilasiirrot ja konvergoi vahvistetut paikalliset ennusteet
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

  // Koodaa inkrementaaliset tilakoodiputket ja toista paikallisesti, luo ANSI-ohjausjonoja terminaalipäivitystä varten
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

### Terminaalijäsennys ja ruudukko

- `VtParser::feed`: skannaa ASCII:n peräkkäiset tulostettavat segmentit sekä CSI / OSC / SGR / DECRQM / Kitty-näppäimistöprotokollan / `DECSCUSR`-kursori-tyylisekvenssit ja päivittää `Screen`:n; käsittelee DEC-välilyönti-merkkijoukon, `IRM`-lisäysreitin, mukautetut välilyöntiasemat, vieritysalueen sisällä tapahtuvat `CUU`/`CUD`-rajojen kiinnittämisen sekä `?5` käänteisnäytön, `?1007` vaihtoehtoisen vieritysukuvaliupeen ja `?1048` kursorin tallennuksen tilat.
- `Screen`: ylläpitää pää- ja varapuskereita sekä vieritysalueita; jokainen `Cell`-ruutu on kiinteästi 8 tavua, värit tallennetaan ruudun jakaman `StyleTable`:n, 200×60-ruudulle noin 96 KiB.
- Grapheme-klusterit: yhdistyvät diakriittimerkit, `U+200D` nollaleveys-yhdistys, `U+FE0F` muunnosvalitsin ja alue-lippuekstraktit pysyvät ehjinä jäsennys-, erotus- ja ANSI-renderöinnissä; puhtaat tekstirivit eivät allokoimaa ylimääräistä muistia.

### Tilain erot ja terminaalisekvenssien renderöinti

- `encode_diff_to_vec` / `decode_apply_diff`: rivitasoisen likaisen alueen ja minimivieritysvihjeen inkrementaalisten kehysten koodaus ja dekodointi.
- `render_ansi`: kirjoittaa suoraan `Vec<u8>`-muotoon ja tuottaa vain vähimmäiskursorin paikannuksen, värikytkennät, osittaisen pyyhinnän ja toistuvan merkin `REP`-sekvenssin; `DECSCNM` käänteisnäyttö ja `?1007` vaihtoehtoinen vieritysukuvaliupe synkronoidaan ulompaan terminaalissa tilojen muuttuessa.

### Tilasynkronointiprotokolla ja syöttöennustus

- `SspHost` / `SspClient`: tarjoaa 8 ms:n yhdistysikkunan, linjanopeuteen perustuvan luovuttavan uudelleenlähetyksen kehyksiä, vahvistuksen konvergenssin ja terminaalikoon synkronoinnin; `DEC 2026` -synkronoityn tulostuksen aikana koko kehys kerätään yhteen, kehyksen menetyksen jälkeen priorisoidaan vahvistetun kuvan uudelleenlähettäminen.
- `PredictionEngine`: tukee neljää tilaa: `Adaptive`, `Always`, `Never`, `Experimental`. Rivin sisällä olevat lisäykset ja backspace siirrävät kursorin jälkeisen tekstin kokonaisuudessaan oikealle tai vasemmalle; laajamerkkien ja grapheme-klustereiden rivillä degeneroidaan peittämiseen; uudet merkit perivät vasemman solun tyylit, palvelinpuolen vahvistuksen jälkeen todelliset tyylit leviävät. Väärät ennusteet kumoavat vain kyseisen ennuste-kauden ja myöhemmät kaudet; salasanaikentelät ja muut kaitteista vailla näkymä-tilanteet eivät koskaan vahvisteta; vahvistuksen edellä ennustusta ei suljeta (hysteresis), pitkän vahvistamattoman ajan alustuksessa käytetään alaviivaa viivästymisen merkiksi. `StatusBanner` voi renderoida uudelleenliittymisen ja heikon verkon ilmoitusnauhoja.

## Suorituskykierittely

${ ./bench/detail.md }
