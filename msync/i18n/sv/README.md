# Inkrementell filsynkronisering via flera vägar

`msync` är ett kommandoradsverktyg för inkrementell synkronisering, avsett för miljöer med hög latens, slumpmässig paketförlust och katalogdistribution över nätverk. Det kan även användas som ett inbäddat bibliotek.

Det etablerar en kontrollkanal via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) och startar automatiskt mottagaren på fjärranheten. Överföringen sker via fyra parallella kanaler för hole punching över dubbelstackad internet och overlay-nätverk. Om hole punching misslyckas faller systemet tillbaka på [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) för multipel TCP-aggregering och använder DPLPMTUD för adaptiv upptäckt av vägens MTU.

På datanivå används FastCDC för innehållsblockning, jämförelse av intervallsammanfattningar, inkrementell direktöverföring med noll RTT samt nollkopierade `Bytes`-ramflöden. `zstd`-genomströmning anpassas dynamiskt efter den faktiska linjehastigheten. Katalogindexet består av en platt, sorterad tabell med prefixsammanfattningar. Stora filer blockas, och både BLAKE3-rot-hashar och blocksammanfattningar beräknas under en enda genomläsning av disken.

## Prestandajämförelse

${ ./bench/overview.md }

## Installation

Både klienten och fjärrmottagaren måste ha `msync` installerat. Om det inte är installerat på fjärranheten returnerar kommandoraden avslutningskoden `127` tillsammans med en installationsanvisning:

```bash
cargo install msync
```

När det endast integreras som ett bibliotek för asynkron inkrementell synkronisering kan standardfunktionen `cli` stängas av i `Cargo.toml` med `default-features = false`.

## Användning

Syntaxen för positionsparametrar är densamma som för vanliga verktyg för katalogsynkronisering. Efter att kontrollkanalen har etablerats via SSH för första gången slutförs hole punching och parallell överföring automatiskt:

```bash
# Skicka en lokal katalog till fjärranheten
msync -avz ./src user@host:/srv/assets

# Förhandsgranska den inkrementella planen och exkludera logg- och temporära filer
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Hämta från fjärranheten till en lokal katalog
msync -avz user@host:/srv/assets ./dst
```

I direktläge lyssnar fjärranheten på flera UDP-portar. Klienten behöver endast ange en ingångsadress; under handskakningsfasen expanderar anslutningen automatiskt till alla portar:

```bash
# Lyssna på fjärranheten; :0 låter systemet tilldela en port som sedan fixeras under sessionen
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Skicka, hämta eller synkronisera i båda riktningarna
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Detektera den lokala NAT-typen samt kandidaddresser för dubbelstack/overlay-nätverk
msync probe
msync probe --json
```

### Inbäddat bibliotek

```rust
//! Exempel som visar hur man använder `StandaloneSecretAuth`, `bind_listener`, `serve_conn` och `run_pull` för att utföra en lokal loopback-hämtningssynkronisering i en enkeltrådad `hio`-körning.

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

## Säkerhet

I direktlägen för UDP/TCP måste en delad nyckel anges med `--secret` eller `--secret-file`. Om ingen nyckel anges returneras ett fel och programmet avslutas direkt, utan att falla tillbaka till det inbyggda standardvärdet. För enbart lokala tester kan `--insecure-dev-secret` användas. Om en anropare av biblioteket inte ställer in `SyncConfig::session_key` genereras en varning och en offentlig utvecklingsnyckel används; i produktionsmiljö måste en nyckel anges explicit.

På datanivå härleds riktad AES-256-GCM-kryptering från sessionsnyckeln. Varje paket valideras och skyddas mot återuppspelning. Manipulerade eller förfalskade kontrollramar nekas redan under dekrypteringen. Nycklar maskeras i `Debug`-utdata och nollas vid frigöring.

Upplösning av lagringsstigar använder filbeskrivaren för synkroniseringsrotkatalogen som ankare. På Linux prioriteras `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; på andra Unix-system används `O_NOFOLLOW` i flera steg för att förhindra att symboliska länkar leder utanför önskat område. Mellan valideringen och den efterföljande öppningen av stigen finns fortfarande ett tidsfönster för konkurrent utbyte. För att helt eliminera TOCTOU måste läs- och skrivoperationerna på disken ändras till att helt och hållet utföras relativt filbeskrivare; detta är en framtida ändring.

## Statuscache

Mappen `.msync/` i synkroniseringsrotkatalogen lagrar blockindex och synkroniseringsbaslinjer för att kunna hoppa över oförändrade filer. Statusfilen har en 16-bytes valideringssvans. Efter skrivning synkroniseras den till disk och dess föräldrakatalog uppdateras. En cache som förstörts vid strömavbrott eller trunkeras kasseras vid laddning och återuppbyggs som vid en första synkronisering.

Endast en skrivsession tillåts samtidigt i samma katalog. `.msync/state.lock` reserveras med `File::try_lock`, och en andra skrivare får omedelbart ett fel. Demonstrationsläge skapar inte denna katalog.

## Parametrar

### Gemensamma parametrar

- `-a`, `--archive`: Förinställning för arkivsynkronisering. En kompatibilitetsflagga som aktiverar rekursiv katalogsynkronisering.
- `-r`, `--recursive`: Skanna kataloger rekursivt (aktiverat som standard).
- `-z`: Aktivera förinställningen för `zstd`-komprimering under överföring.
- `-v`, `--verbose`: Visa detaljerad statistik om överföringen.
- `-q`, `--quiet`: Undertryck all utdata utom felmeddelanden.
- `-P`, `--progress`: Visa telemetri om överföringsförloppet.
- `-n`, `--dry-run`: Demonstrera synkroniseringsplanen utan att skriva till eller radera filer på disken.
- `--stall-timeout <SECS>`: Avbryt om inga inkrementella byten anländer eller om inga skrivningar till disk sker inom angivna sekunder (standard `60`, `0` inaktiverar).
- `--exclude <PATTERN>`: Exkludera stigar enligt ett mönster med jokertecken. Kan anges flera gånger.
- `--subdir <PATH>`: Begränsa synkroniseringen till en relativ underkatalog.
- `--no-gitignore`: Läs inte `.gitignore`.
- `--ignore-file <PATH>`: Ange en anpassad fil med ignoransregler.
- `--delete`: Synkronisera raderingar till den andra sidan.
- `--conflict <POLICY>`: Hantera konflikter med antingen `newest` (standard) eller `keep-both`.
- `--watch`: Håll utkik efter ändringar i filsystemet och synkronisera inkrementellt.

### Överföring och anslutning

- `-p`, `--ssh-port <PORT>`: Ange en alternativ port för SSH-anslutningen.
- `-i`, `--identity <KEY_PATH>`: Ange en SSH-privatnyckel. Kan anges flera gånger.
- `--remote-bin <BIN>`: Sökväg till `msync` som körs på fjärranheten. Standard är `msync`.
- `--strict-host-key <POLICY>`: Policy för SSH-värdnycklar. Valbara värden är `accept-new` (standard), `strict` och `insecure`.
- `--tcp-only`: Hoppa över UDP-hole punching och aktivera istället multipel TCP-aggregering via [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) med koordinering via SSH.
- `--ports <N>`: Antal parallella UDP-portar för aggregering, i intervallet `1..=8`. Standard är `4`.
- `--tcp-conns <N>`: Antal parallella TCP-anslutningar vid fallback till TCP eller när `--tcp-only` används, i intervallet `1..=6`. Standard är `3`. Alla delar en enda slumpmässigt vald lyssnarport.
- `--workers <N>`: Antal beräkningstrådar. `0` innebär automatisk anpassning.
- `--no-pin`: Inaktivera CPU-affinitet för trådbindning.
- `--cc <MODE>`: läge för trängselkontroll, valfria värden är `highspeed` (standard), `smooth` och `balanced`.
- `--compress <LEVEL>`: `zstd`-nivå, valfria värden är `auto` (standard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` och `high`.

### Autentisering och utdata

- `--secret <TEXT>`: delad nyckel för direktanslutningsläge.
- `--secret-ro`: autentisera med skrivskyddade behörigheter.
- `--secret-file <PATH>`: läs in den delade nyckeln från en fil.
- `--insecure-dev-secret`: tillåt inbyggda utvecklingsnycklar, endast för lokala tester.
- `--json`: skicka överföringstelemetri i JSON-format.
- `-V`, `--version`: visa versionsinformation.

### Underkommandon

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: övervaka en katalog; `--once` motsvarar `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: skicka en katalog eller en enskild fil.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: hämta till en lokal katalog.
- `sync <LOCAL_DIR> <PEER>`: tvåvägssynkronisering.
- `probe`: visa information om lokal NAT och nätverksgränssnitt, kan användas tillsammans med `--json`.

## Detaljerad prestandautvärdering

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Enskild Criterion-mikrobenchmark (macOS arm64): en genomkörning med 64 MiB blandad belastning, FastCDC + BLAKE3, ger cirka 966 MiB/s; insättning av 100 000 platta indexposter tar cirka 21,1 ms (4,7 miljoner poster/s).

${ ./bench/detail.md }
