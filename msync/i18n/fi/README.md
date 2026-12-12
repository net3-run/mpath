# Monipolkuinen inkrementaalinen tiedostojen synkronointi

`msync` on korkea viive, satunnainen pakettihävikki ja verkkojen väliseen hakemistojen jakeluun suunniteltu inkrementaalisen synkronoinnin komentorivityökalu, jota voidaan käyttää myös upotettavana kirjastona.

Se perustaa [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) -kanavan hallintayhteydeksi ja käynnistää etäpäässä automaattisesti vastaanottimen. Siirto tapahtuu samanaikaisesti neljän kanavan kautta kaksipinoisen julkisen verkon ja peiteverkon läpi; läpäisyn epäonnistuessa siirrytään [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) -monikanavaisiin TCP-aggregointiin ja DPLPMTUD-muodossa tapahtuvaan polun MTU:n mukautuvaan mittaukseen.

Datakerros käyttää FastCDC-pohjaista sisällön lohkojakoa, aluekohtaisten tiivistelmien vertailua, nollan RTT:n inkrementaalista suoraa lähetystä sekä kopioimattomia `Bytes`-kehystulvia. `zstd`-läpikulkukompressio mukautuu todellisen linjanopeuden mukaan. Hakemistoindeksi koostuu tasaisesta lajitellusta taulukosta ja etuliitettiivistelmistä. Suurten tiedostojen lohkojako, BLAKE3-juurihahmo ja lohkojen tiivistelmät lasketaan yhdellä levyllä suoritettavalla lukukierroksella.

## Suorituskykyvertailu

${ ./bench/overview.md }

## Asennus

Sekä asiakas että etäpään vastaanotin vaativat `msync`-asennuksen. Jos etäpäässä ei ole asennusta, komentorivi palauttaa poistumiskoodin `127` ja näyttää asennusohjeen:

```bash
cargo install msync
```

Jos työkalu integroidaan ainoastaan epäsynkronoiseksi inkrementaaliseksi synkronointikirjastoksi, oletusominaisuus `cli` voidaan poistaa tiedostossa `Cargo.toml` määrittämällä `default-features = false`.

## Käyttö

Sijaintiparametrien syntaksi on sama kuin yleisissä hakemistojen synkronointityökaluissa. Kun hallintakanava on perustettu SSH:n kautta ensimmäisen kerran, läpäisy ja samanaikainen siirto käynnistyvät automaattisesti:

```bash
# Lähetä paikallinen hakemisto etäpäähän
msync -avz ./src user@host:/srv/assets

# Esikatso inkrementaalinen suunnitelma ja jätä lokit sekä väliaikaiset tiedostot pois
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Hae etäpäältä paikalliseen hakemistoon
msync -avz user@host:/srv/assets ./dst
```

Suorayhteystilassa etäpää kuuntelee useita UDP-portteja. Asiakkaalle riittää yksi sisäänmenosoite, ja käsittelyvaiheessa yhteys laajennetaan automaattisesti kaikkiin portteihin:

```bash
# Etäpään kuuntelu; :0 määrää järjestelmän valitseman portin ja pitää sen vakiona istuntojen välillä
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Lähetys, haku tai kaksisuuntainen synkronointi
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Tunnista koneen NAT-tyyppi sekä kaksipinoisen verkon ja peiteverkon mahdolliset osoitteet
msync probe
msync probe --json
```

### Upotettava kirjasto

```rust
//! Esimerkki paikallisen silmukkahakemiston synkronoinnista yhdessä säieessä toimivassa `hio`-ajoympäristössä käyttäen `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ja `run_pull`.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Turvallisuus

Suorayhteys-UDP-/TCP-tilat edellyttävät jaetun avaimen toimittamista (`--secret` tai `--secret-file`). Ilman sitä ohjelma ilmoittaa virheen ja poistuu välittömästi eikä enää palaa sisäänrakennettuun oletusarvoon. Vain paikallista testausta varten voidaan käyttää `--insecure-dev-secret`-asetusta. Jos kirjastokutsussa `SyncConfig::session_key` ei ole asetettu, siitä annetaan varoitus ja käytetään julkista kehitysavainta. Tuotantoympäristössä avain on toimitettava nimenomaisesti.

Datakerros salaa tiedot istuntoavaimesta johdetulla suuntautuneella AES-256-GCM-salauksella, tarkistaa jokaisen paketin ja suojaa uusintatoimituksia vastaan. Väärennetyt tai muokatut hallintakehykset torjutaan jo salauksen purkuvaiheessa. Avaimet peitetään `Debug`-tulosteessa ja nollataan vapautettaessa.

Tiedostojen tallennuspolkujen tarkistuksessa käytetään synkronoinnin juurihakemiston tiedostodeskriptoria ankkurina. Linuxissa käytetään ensisijaisesti `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`-toimintoa, ja muissa Unix-järjestelmissä tarkistetaan asteittain `O_NOFOLLOW`-lippu symbolisten linkkien kiertämisen estämiseksi. Tarkistuksen ja myöhemmän polkukohtaisen avaamisen välillä on silti samanaikainen korvausikkuna. TOCTOU-virheiden täydellinen poistaminen edellyttäisi tiedostojen lukemisen ja kirjoittamisen muuttamista täysin fd-pohjaisiksi suhteellisiksi operaatioiksi. Tämä on tuleva kehityskohteena.

## Tila välimuistissa

Synkronoinnin juurihakemistossa oleva `.msync/`-hakemisto tallentaa lohko-indeksit ja synkronoinnin vertailupisteen, jotta muuttumattomat tiedostot voidaan ohittaa. Tilatiedosto sisältää 16 tavun tarkistuslopetteen. Sen kirjoittamisen jälkeen tiedosto synkronoidaan levylle ja emohakemisto päivitetään. Sähkökatkon tai tiedoston katkeamisen aiheuttama välimuisti hylätään ladattaessa, ja se rakennetaan uudelleen ensimmäisen synkronoinnin yhteydessä.

Samaan hakemistoon sallitaan kerrallaan vain yksi kirjoitusistunto. `.msync/state.lock`-tiedosto varataan `File::try_lock`-toiminnolla, ja toinen kirjoittaja saa välittömästi virheen. Harjoittelutilassa tätä hakemistoa ei luoda.

## Parametrit

### Yleiset parametrit

- `-a`, `--archive`: Arkistointisynkronoinnin esiasetus, yhteensopivuusmerkintä, joka ottaa käyttöön hakemistojen rekursiivisen käsittelyn.
- `-r`, `--recursive`: Hakemiston rekursiivinen skannaus (oletusarvoisesti käytössä).
- `-z`: `zstd`-siirtokompression esiasetuksen käyttöönotto.
- `-v`, `--verbose`: Siirto-tilastojen yksityiskohtainen tulostaminen.
- `-q`, `--quiet`: Virhetilanteisiin kuulumattoman tulosteen vaimentaminen.
- `-P`, `--progress`: Siirron etenemisen mittaroinnin tulostaminen.
- `-n`, `--dry-run`: Synkronointisuunnitelman harjoittelu ilman levytiedostojen kirjoittamista tai poistamista.
- `--stall-timeout <SECS>`: Keskeytä siirto, jos inkrementaalisia tavuja ei saavu tai levykirjoitusta ei tapahdu annetun sekuntimäärän aikana (oletus `60`, `0` poistaa rajoituksen).
- `--exclude <PATTERN>`: Jätä polut pois vastaten määritettyä jokerimerkkikaavaa; parametri voidaan määrittää useita kertoja.
- `--subdir <PATH>`: Rajaa synkronointialue suhteelliseen alihakemistoon.
- `--no-gitignore`: Älä lue `.gitignore`-tiedostoa.
- `--ignore-file <PATH>`: Määritä mukautettu sivuutussääntöjen tiedosto.
- `--delete`: Synkronoi poistot vastakkaiseen päähän.
- `--conflict <POLICY>`: Konfliktien ratkaisupolitiikka; valittavissa `newest` (oletus) tai `keep-both`.
- `--watch`: Tarkkaile jatkuvasti tiedostojärjestelmän muutoksia ja synkronoi inkrementaalisesti.

### Siirto ja yhteys

- `-p`, `--ssh-port <PORT>`: Korvaa SSH-yhteyden portin.
- `-i`, `--identity <KEY_PATH>`: Määritä SSH-yksityisavain; parametri voidaan määrittää useita kertoja.
- `--remote-bin <BIN>`: Etäpäässä suoritettavan `msync`-ohjelman polku; oletusarvo `msync`.
- `--strict-host-key <POLICY>`: SSH-isäntäavaimen toimintapolitiikka; valittavissa `accept-new` (oletus), `strict` tai `insecure`.
- `--tcp-only`: Ohita UDP-läpäisy ja käytä SSH:n koordinoimaa [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) -monikanavaista TCP-aggregointia.
- `--ports <N>`: Samanaikaisten UDP-porttien määrä aggregoinnissa; vaihtoehdot `1..=8`, oletus `4`.
- `--tcp-conns <N>`: TCP-yhteyksien määrä TCP-takaisinvalinnassa tai `--tcp-only`-tilassa; vaihtoehdot `1..=6`, oletus `3`. Kaikki yhteydet käyttävät yhtä satunnaista kuunteluporttia.
- `--workers <N>`: Laskentasäikeiden määrä; `0` tarkoittaa automaattista määritystä.
- `--no-pin`: Poista CPU-ydinten affiniteetin lukitseminen käytöstä.
- `--cc <MODE>`: ruuhansääntelytila, vaihtoehdot `highspeed` (oletus), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd`-taso, vaihtoehdot `auto` (oletus), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Todennus ja tuotos

- `--secret <TEXT>`: jaettu avain suorayhteyden tilassa.
- `--secret-ro`: todennus vain luku-oikeudella.
- `--secret-file <PATH>`: lue jaettu avain tiedostosta.
- `--insecure-dev-secret`: salli sisäänrakennetut kehitysavaimet, tarkoitettu vain paikalliseen testaukseen.
- `--json`: tulosta siirron telemetria JSON-muodossa.
- `-V`, `--version`: näytä versiotiedot.

### Alikomennot

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: kuuntele hakemistoa; `--once` vastaa `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: lähetä hakemisto tai yksittäinen tiedosto.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: hae tiedot paikalliseen hakemistoon.
- `sync <LOCAL_DIR> <PEER>`: kaksisuuntainen synkronointi.
- `probe`: tulosta laitteen NAT- ja rajapintaprofiili; voidaan käyttää yhdessä parametrin `--json` kanssa.

## Suorituskykyarvioinnin yksityiskohdat

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Yksittäisellä koneella suoritettu Criterion-mikrovertailu (macOS arm64): 64 MiB:n sekalainen kuormitus yhdellä kierroksella FastCDC + BLAKE3 noin 966 MiB/s; 100 000 tasomaisen indeksin merkin lisäys noin 21,1 ms (4,7 M merkkiä/s).

${ ./bench/detail.md }
