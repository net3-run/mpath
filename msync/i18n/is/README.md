# Fjölleið aukningasamstilling skráa

`msync` er skipalínutæki til aukningasamstillingar sem er hannað fyrir háa tafir, tilviljanda pakkaþjöppun og dreifingu skráa yfir net. Það má einnig nota það sem innbyggða bókasafn.

Það opnar stýrirás með [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) og ræsjálfkrafa móttökutækið á fjarlægum stað. Gögnum er miðlað samtímis í gegnum fjórar rásir yfir tvílagan almennan net og yfirlagarneti; ef gatagerð tekst ekki er farið aftur í [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) samþættingu fleiri TCP-rása og DPLPMTUD er notað til aðlögunarprófunar á MTU rásarinnar.

Gagnalagið notar FastCDC til að skipta efni í hluta, samanburð sviðsytlar, aukningarsending án RTT og `Bytes`-rammastreymi án afritunar. `zstd` er beitt með sjálfvirkri aðlögun að raunverulegum nethraða. Vísitala möppunnar er flöt sortuð töflua með forskeytayslum. Stóraskraskipting, BLAKE3-rótahyggla og hlutasamánir er allt framkvæmt í einum diskalæsiskoðunum.

## Afköstasamanburður

${ ./bench/overview.md }

## Uppsetning

Viðskiptatækið og móttakinn á fjarlægum stað þurfa báðir að hafa `msync` uppsett. Ef það er ekki uppsett á fjarlægum stað skilar skipalínan frá sér brottförarkóða `127` ásamt uppsetningarskilaboðum:

```bash
cargo install msync
```

Þegar það er aðeins samþætt sem ósamhliða aukningasamstillibókasafn má slökkva á sjálfgefnum `cli`-eiginleika í `Cargo.toml` (`default-features = false`).

## Notkun

Staðsetningarbreytuskilgreining er í samræmi við algengar skráasamstillitæki. Eftir að stýrirás hefur verið stofnuð í gegnum SSH í fyrsta sinn er gatagerð og samtímis miðlun framkvæmd sjálfkrafa:

```bash
# Senda staðbundna möppu til fjarlægs staðar
msync -avz ./src user@host:/srv/assets

# Forskoða aukningaráætlun og útiloka dagbækur og bráðaskrár
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Sækja frá fjarlægum stað til staðbundinnar möppu
msync -avz user@host:/srv/assets ./dst
```

Í beintengingarlíkönum hlustar móttakinn á fleiri UDP-hliðum. Viðskiptatækið þarf aðeins eina inngangslýsingu; á samskiptastiginu verða allar hliðar bættar við sjálfkrafa:

```bash
# Hlustun á fjarlægum stað; :0 lætur kerfið úthluta hlið sem er föst milli samsetninga
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Senda, sækja eða samstilla í báðar áttir
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Kanna NAT-gerð vélbúnaðarins og mögulegar tvílagar- og yfirlagarnetlysar
msync probe
msync probe --json
```

### Innbyggð bókasöfn

```rust
//! Sýnir hvernig á að nota `StandaloneSecretAuth`, `bind_listener`, `serve_conn` og `run_pull` til að framkvæma staðbundna hringrásaríögnun í einþræðju `hio`-keyrslu.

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

## Öryggi

Í beintengingarlíkönum með UDP/TCP verður að gefa upp sameiginlegt lykil (`--secret` eða `--secret-file`). Ef það vantar birtist villuskilaboð beint og forritið hættir; farið er ekki aftur yfir í sjálfgefna gildið. Til staðbundinna prófana má nota `--insecure-dev-secret`. Ef `SyncConfig::session_key` er ekki stillt í bókasafnskalli verður viðvörun birt og opinber þróunarlykill er notaður; í framleiðslu þarf að gefa hann skýrt upp.

Gagnalagið dregur stefnubundna AES-256-GCM dulkóðun frá sessarlykli. Hvert pakka er staðfært og endurtekningar eru hindraðar; breyttar eða falsaðar stýrirámur eru hafnaðar strax á dulkóðunarskeiðinu. Lyklar eru dulmáluðir í `Debug`-úttaki og núllaðir við losun.

Greining niðursetuleiðar notar skráarlýsingar rótarmöppunnar í samstillinu sem festipunkta: á Linux er `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` forgangsveitt, en á öðrum Unix-kerfum er `O_NOFOLLOW` notað stig af stigi til að koma í veg fyrir að táknhlekkir sleppi út. Samhliða skiptingartími er enn til staðar milli staðfestingarinnar og síðari opnunrar leiðarinnar. Til að fjarlægja TOCTOU að fullu þarf að breyta niðursetu- og lestrar- og skriftaraðgerðum yfir í algjörar fd-viðmiðaðar aðgerðir; það er verkefni fyrir síðari umbætur.

## Staðsetningargeymsla

`.msync/` í rótarmöppunni í samstillinu geymir hlutavísitölur og samstillingargrundvöll til að sleppa skráum sem ekki hafa breyst. Staðsetningarskráin hefur 16 bíta staðfestingarloka. Eftir skrift er hún samstillt niður á disk og yfirfarið er yfirmappan. Geymsla sem hefur verið rýmd vegna rafmagnsleysis eða skurðar er hafnað við hleðslu og endurgerð sem fyrsta samstilling.

Aðeins ein skriftarsamsetning er leyfð í sömu möppu í einu: `.msync/state.lock` er náð með `File::try_lock`, og annar skrifandi fær beint villuskilaboð. Æfingalíkan býr ekki til þessa möppu.

## Stikar

### Almennir stikar

- `-a`, `--archive`: Forstillt gildi fyrir safnsamstillingu; samhæfni-merki sem virkjar endurkvæma möppugreiningu.
- `-r`, `--recursive`: Greina möppu endurkvæmt (sjálfgefið virkt).
- `-z`: Virkja `zstd`-samþjöppun fyrir miðlun.
- `-v`, `--verbose`: Sýna ítarlegar miðlunartölfræðilegar upplýsingar.
- `-q`, `--quiet`: Hylja úttak sem ekki er villa.
- `-P`, `--progress`: Sýna miðlunarframvindu.
- `-n`, `--dry-run`: Æfa samstillingu án þess að skrifa eða eyða skráum á disk.
- `--stall-timeout <SECS>`: Hætta miðlun ef engin aukningarbítt berast eða ef ekkert er skrifað niður á disk í tilteknum sekúndum (sjálfgefið `60`; `0` slökkvar á þessu).
- `--exclude <PATTERN>`: Útiloka stíga með villimynstri; má tilgreina ítrekað.
- `--subdir <PATH>`: Takmarka samstillingu við tiltæka undirmöppu.
- `--no-gitignore`: Ekki lesa `.gitignore`.
- `--ignore-file <PATH>`: Tilgreina sérsniðna skrá með hunsemireglum.
- `--delete`: Samstilla eyðingar að mótpartinum.
- `--conflict <POLICY>`: Ákvörða hvernig á að leysa árekstra; mögulegt er `newest` (sjálfgefið) eða `keep-both`.
- `--watch`: Hlusta stöðugt eftir breytingum á skráakerfinu og framkvæma aukningasamstillingu.

### Miðlun og tengingar

- `-p`, `--ssh-port <PORT>`: Yfirskrifa SSH-tengihlið.
- `-i`, `--identity <KEY_PATH>`: Tilgreina SSH-lykil; má tilgreina ítrekað.
- `--remote-bin <BIN>`: Slóð að `msync` sem keyrt er á fjarlægum stað; sjálfgefið `msync`.
- `--strict-host-key <POLICY>`: Stjórnun SSH-hýsislykla; mögulegt er `accept-new` (sjálfgefið), `strict` eða `insecure`.
- `--tcp-only`: Sleppa UDP-gatagerð og virkja [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) samþættingu fleiri TCP-rása með SSH-samstillingu.
- `--ports <N>`: Fjöldi samtímis UDP-hliða fyrir samþættingu; bil `1..=8`, sjálfgefið `4`.
- `--tcp-conns <N>`: Fjöldi samtímis TCP-tenginga við TCP-tilbaka eða `--tcp-only`; bil `1..=6`, sjálfgefið `3`, og allar nota sömu tilviljaða hlustunahlið.
- `--workers <N>`: Fjöldi reiknithræða; `0` merkir sjálfvirk úthlutun.
- `--no-pin`: Slökkva á CPU-kjarnatengingu.
- `--cc <MODE>`: Stýrihamstur fyrir umferðarþrengingar; möguleikar eru `highspeed` (sjálfgefið), `smooth` og `balanced`.
- `--compress <LEVEL>`: Stig `zstd`; möguleikar eru `auto` (sjálfgefið), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` og `high`.

### Auðkenning og úttak

- `--secret <TEXT>`: Sameiginlegt lykilorð fyrir beina tengingu.
- `--secret-ro`: Auðkenning með aðeins-lestriheimild.
- `--secret-file <PATH>`: Lesa sameiginlegt lykilorð úr skrá.
- `--insecure-dev-secret`: Leyfa innbyggðum þróunarlykilorðum; ætlað aðeins fyrir staðbundna prófun.
- `--json`: Sendi mæligögn um flutninginn sem JSON.
- `-V`, `--version`: Sýnir útgáfuplýsingar.

### Undirskipanir

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Hlustar á möppu; `--once` jafngildir `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Sendir möppu eða einstaka skrá.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Sóttir inn í staðbundna möppu.
- `sync <LOCAL_DIR> <PEER>`: Tvíhliða samstilling.
- `probe`: Sýnir eiginleika NAT- og tengimyndsins á vélinni; má nota ásamt `--json`.

## Ítarlegar afkastamælingar

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Criterion-smáviðmiðun á einni vél (macOS arm64): Einn umferðarferill af 64 MiB blandaðs álags með FastCDC + BLAKE3 nær um 966 MiB/s; innskot 100.000 flatarra vísitalna tekur um 21,1 ms (4,7 milljónir færslur á sekúndu).

${ ./bench/detail.md }
