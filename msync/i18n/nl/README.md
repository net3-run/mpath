# Incrementele synchronisatie van bestanden via meerdere paden

`msync` is een command-line tool voor incrementele synchronisatie, ontworpen voor hoge latentie, willekeurig pakketverlies en distributie over netwerkdirectories. Het kan ook als ingebedde bibliotheek worden gebruikt.

Het maakt een controlekanaal via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) en start automatisch de ontvanger op de remote machine. Vervolgens worden vier kanalen tegelijkertijd geopend via een dual-stack openbaar netwerk en een overlaynetwerk. Als het openen van de kanalen mislukt, wordt teruggevallen op [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) voor multi-path TCP-aggregatie, waarbij DPLPMTUD wordt gebruikt om de pad-MTU adaptief te detecteren.

Voor de datastroom worden FastCDC voor inhoudsfragmentatie, range-samenvatting voor vergelijking, zero-RTT incrementele directe push en zero-copy `Bytes`-framestromen gebruikt. De `zstd`-doorvoer wordt adaptief ingesteld op basis van de werkelijke lijnsnelheid. De directory-index bestaat uit een platte, gesorteerde tabel met prefix-samenvattingen. Grote bestanden worden gefragmenteerd, en zowel de BLAKE3-root-hash als de fragment-samenvattingen worden in één enkele schijflezing berekend.

## Prestatievergelijking

${ ./bench/overview.md }

## Installatie

Zowel de client als de remote ontvanger moeten `msync` geïnstalleerd hebben. Als het op de remote machine niet is geïnstalleerd, geeft de command-line een exitcode `127` en een installatie-instructie terug:

```bash
cargo install msync
```

Wanneer het alleen als asynchrone incrementele synchronisatiebibliotheek wordt geïntegreerd, kan het standaard `cli`-kenmerk in `Cargo.toml` worden uitgeschakeld (`default-features = false`).

## Gebruik

De syntaxis voor positieparameters is identiek aan die van gangbare directorysynchronisatietools. Nadat het controlekanaal voor het eerst via SSH is opgezet, worden het openen van de kanalen en de gelijktijdige overdracht automatisch voltooid:

```bash
# Lokale directory naar de remote machine pushen
msync -avz ./src user@host:/srv/assets

# Incrementeel plan bekijken en log- en tijdelijke bestanden uitsluiten
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Van de remote machine naar de lokale directory halen
msync -avz user@host:/srv/assets ./dst
```

In de directe verbindingsmodus luistert de remote machine op meerdere UDP-poorten. De client heeft slechts één ingangsadres nodig; tijdens de handshake worden automatisch alle poorten uitgebreid:

```bash
# Remote luisteren; :0 laat het systeem een poort toewijzen en deze vastzetten voor de sessie
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Pushen, halen of bidirectioneel synchroniseren
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# NAT-type van de lokale machine en kandidaatadressen voor dual-stack/overlaynetwerk detecteren
msync probe
msync probe --json
```

### Ingebouwde bibliotheek

```rust
//! Voorbeeld van het gebruik van `StandaloneSecretAuth`, `bind_listener`, `serve_conn` en `run_pull` in een single-threaded `hio`-runtime voor een lokale loopback-synchronisatie.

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

## Beveiliging

Voor directe UDP/TCP-modi is een gedeelde sleutel verplicht (`--secret` of `--secret-file`). Als deze ontbreekt, wordt direct een foutmelding gegeven en wordt het programma afgesloten, zonder terug te vallen op de ingebouwde standaardwaarde. Voor lokaal testen kan `--insecure-dev-secret` worden gebruikt. Als een bibliotheekaanroep geen `SyncConfig::session_key` instelt, wordt een waarschuwing gegeven en wordt de openbare ontwikkelingssleutel gebruikt; in productieomgevingen moet deze expliciet worden meegegeven.

De datastroom wordt versleuteld met richtingsspecifieke AES-256-GCM, afgeleid van de sessiesleutel. Elk pakket wordt geverifieerd en beschermd tegen herhaling. Gemanipuleerde of vervalste controleframes worden al tijdens het decryptiestadium geweigerd. Sleutels worden gemaskeerd in `Debug`-output en na vrijgave gewist.

De padresolutie voor het opschrijven naar de schijf gebruikt de file descriptor van de synchronisatieroot als ankerpunt: op Linux wordt bij voorkeur `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` gebruikt; op andere Unix-systemen wordt stapsgewijs `O_NOFOLLOW` toegepast om symlink-escape te voorkomen. Tussen de verificatie en het daaropvolgende openen van het pad bestaat nog steeds een concurrentievenster voor vervanging. Om TOCTOU volledig te elimineren, moeten de schrijf- en leesoperaties op de schijf worden omgezet naar volledig relatieve fd-operaties; dit is een toekomstige aanpassing.

## Statuscache

De map `.msync/` in de synchronisatieroot slaat de fragmentindex en de synchronisatiebaseline op, zodat ongewijzigde bestanden kunnen worden overgeslagen. De statusbestanden hebben een 16-byte controle-suffix. Na het schrijven worden ze gesynchroniseerd met de schijf en wordt de bovenliggende directory bijgewerkt. Beschadigde of afgekapte caches worden bij het laden verworpen en opnieuw opgebouwd als een eerste synchronisatie.

In dezelfde directory is slechts één schrijfsessie tegelijk toegestaan: `.msync/state.lock` wordt bezet door `File::try_lock`. Een tweede schrijver krijgt direct een foutmelding. In de oefenmodus wordt deze map niet aangemaakt.

## Parameters

### Algemene parameters

- `-a`, `--archive`: Voorinstelling voor archiefsynchronisatie, een compatibiliteitsvlag die recursieve directorysynchronisatie inschakelt.
- `-r`, `--recursive`: Recursief scannen van de directory (standaard ingeschakeld).
- `-z`: Voorinstelling voor `zstd`-compressie tijdens de overdracht inschakelen.
- `-v`, `--verbose`: Gedetailleerde overdrachtsstatistieken weergeven.
- `-q`, `--quiet`: Niet-foutgerelateerde output onderdrukken.
- `-P`, `--progress`: Overdrachtsvoortgangstelemetrie weergeven.
- `-n`, `--dry-run`: Synchronisatieplan oefenen zonder bestanden op de schijf te schrijven of te verwijderen.
- `--stall-timeout <SECS>`: Annuleer de overdracht als er geen incrementele bytes binnenkomen of als het opschrijven naar de schijf langer dan het opgegeven aantal seconden duurt (standaard `60`, `0` schakelt dit uit).
- `--exclude <PATTERN>`: Paden uitsluiten op basis van een wildcardpatroon; kan meerdere keren worden opgegeven.
- `--subdir <PATH>`: Het synchronisatiebereik beperken tot een relatieve subdirectory.
- `--no-gitignore`: `.gitignore` niet lezen.
- `--ignore-file <PATH>`: Een aangepast bestand met negeerregels opgeven.
- `--delete`: Verwijderingsoperaties synchroniseren naar de tegenpartij.
- `--conflict <POLICY>`: Conflictbeslissingsbeleid; opties zijn `newest` (standaard) of `keep-both`.
- `--watch`: Continu luisteren naar bestandssysteemwijzigingen en incrementeel synchroniseren.

### Overdracht en verbinding

- `-p`, `--ssh-port <PORT>`: SSH-verbindingpoort overschrijven.
- `-i`, `--identity <KEY_PATH>`: SSH-privésleutel opgeven; kan meerdere keren worden opgegeven.
- `--remote-bin <BIN>`: Pad naar de op de remote machine te draaien `msync`-versie; standaard `msync`.
- `--strict-host-key <POLICY>`: Beleid voor SSH-hostkeys; opties zijn `accept-new` (standaard), `strict` of `insecure`.
- `--tcp-only`: UDP-kanaalopenen overslaan en via SSH-coördinatie [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) multi-path TCP-aggregatie inschakelen.
- `--ports <N>`: Aantal gelijktijdige UDP-poorten voor aggregatie, bereik `1..=8`, standaard `4`.
- `--tcp-conns <N>`: Aantal gelijktijdige TCP-verbindingen bij terugval op TCP of bij `--tcp-only`, bereik `1..=6`, standaard `3`; ze delen één willekeurig luisterpoort.
- `--workers <N>`: Aantal rekenthreads; `0` betekent automatisch toewijzen.
- `--no-pin`: CPU-core-affiniteit uitschakelen.
- `--cc <MODE>`: congestiebeheermodus; beschikbare opties zijn `highspeed` (standaard), `smooth` en `balanced`.
- `--compress <LEVEL>`: `zstd`-niveau; beschikbare opties zijn `auto` (standaard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` en `high`.

### Authenticatie en uitvoer

- `--secret <TEXT>`: gedeelde sleutel voor de directe verbindingsmodus.
- `--secret-ro`: authenticatie met alleen-lezenrechten.
- `--secret-file <PATH>`: leest de gedeelde sleutel uit een bestand.
- `--insecure-dev-secret`: staat de ingebouwde ontwikkelingssleutel toe, uitsluitend voor lokaal testen.
- `--json`: geeft overdrachtstelemetrie uit in JSON-formaat.
- `-V`, `--version`: toont de versie-informatie.

### Subcommando's

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: luistert naar een map; `--once` is equivalent aan `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: stuurt een map of een enkel bestand.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: haalt gegevens op naar een lokale map.
- `sync <LOCAL_DIR> <PEER>`: tweerichtingssynchronisatie.
- `probe`: toont een profiel van de lokale NAT en interfaces, kan gecombineerd worden met `--json`.

## Details van de prestatietests

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Criterion-microbenchmark op één machine (macOS arm64): een enkele doorloop van een gemengde 64 MiB-belasting met FastCDC + BLAKE3 levert circa 966 MiB/s op; het invoegen van 100.000 vlakke index-items duurt circa 21,1 ms (4,7 miljoen items/s).

${ ./bench/detail.md }
