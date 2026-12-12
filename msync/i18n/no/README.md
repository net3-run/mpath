# Inkrementell filsynkronisering via flere ruter

`msync` er et kommandolinjeverktøy for inkrementell synkronisering, designet for miljøer med høy forsinkelse, tilfeldig pakketap og katalogdistribusjon på tvers av nettverk. Det kan også brukes som et innebygd bibliotek.

Den etablerer en kontrollkanal via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) og starter automatisk mottakeren på fjernmaskinen, deretter gjennomfører samtidige hullslagninger via fire kanaler over dobbeltstakk-publiske nettverk og overliggende nettverk. Hvis hullslagningen mislykkes, faller den tilbake til flerveis TCP-aggregering med [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og bruker DPLPMTUD til adaptiv oppdagelse av rutens MTU.

Dataplanet bruker FastCDC for innholdsbasert blokkering, sammenligning av områdesummer, null-RTT inkrementell direkteoverføring og nullkopierte `Bytes`-rammestrømmer, og tilpasser transparent `zstd`-gjennomføring til den faktiske linjehastigheten. Katalogindeksen er en flat, sortert tabell med prefikssummer. Blokkering av store filer, BLAKE3-rotshasj og blokksummer beregnes alle i én eneste gjennomlesning av disken.

## Ytelsesammenligning

${ ./bench/overview.md }

## Installasjon

Både klienten og mottakeren på fjernmaskinen må ha `msync` installert. Hvis det ikke er installert på fjernmaskinen, returnerer kommandolinjen avlusningskoden `127` med en installasjonsveiledning:

```bash
cargo install msync
```

Når det bare integreres som et bibliotek for asynkron inkrementell synkronisering, kan standardfunksjonen `cli` deaktiveres i `Cargo.toml` (`default-features = false`).

## Bruk

Syntaksen for posisjonsparametere er den samme som for vanlige katalogsynkroniseringsverktøy. Etter at kontrollkanalen er opprettet via SSH for første gang, gjennomføres hullslagning og samtidige overføringer automatisk:

```bash
# Send den lokale katalogen til fjernmaskinen
msync -avz ./src user@host:/srv/assets

# Vis forhåndsvisning av den inkrementelle planen og utelat loggfiler og midlertidige filer
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Hent fra fjernmaskinen til den lokale katalogen
msync -avz user@host:/srv/assets ./dst
```

I direktekoblingsmodus lytter fjernmaskinen på flere UDP-porter. Klienten trenger bare én inngangsadresse; under håndtrykket utvides forbindelsen automatisk til alle portene:

```bash
# Lytt på fjernmaskinen; :0 lar systemet tildele en port og holde den fast mellom økter
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Send, hent eller synkroniser i begge retninger
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Oppdag NAT-typen for lokalmaskinen samt kandidater for dobbeltstakk/overliggende nettverk
msync probe
msync probe --json
```

### Innebygd bibliotek

```rust
//! Eksempel på hvordan man bruker `StandaloneSecretAuth`, `bind_listener`, `serve_conn` og `run_pull` i et enkelttrådet `hio`-kjøremiljø for lokal ringback-henting og synkronisering.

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

## Sikkerhet

I UDP/TCP-modus for direktekobling må en delt nøkkel oppgis (`--secret` eller `--secret-file`). Hvis den mangler, rapporteres feil umiddelbart og programmet avsluttes uten å gå tilbake til den innebygde standardverdien. For lokale tester kan `--insecure-dev-secret` brukes. Hvis en bibliotekkall ikke har satt `SyncConfig::session_key`, utstedes en advarsel og en offentlig utviklingsnøkkel brukes. I produksjonsmiljøer må nøkkelen oppgis eksplisitt.

Dataplanet utleder en retningsspesifikk AES-256-GCM-kryptering fra øktenøkkelen, med pakkevis verifisering og beskyttelse mot gjentakelse. Manipulerte eller falske kontrollrammer avslås allerede ved dekryptering. Nøkler maskeres i `Debug`-utdata og nullstilles ved frigjøring.

Stiopplossing for lagring på disk bruker filbeskrivelsen til synkroniseringsroten som ankerpunkt: På Linux prioriteres `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, mens andre Unix-systemer gradvis kontrollerer med `O_NOFOLLOW` for å forhindre at symbolske lenker brukes til å unnslippe. Det finnes fortsatt et tidsvindu for samtidige utskiftninger mellom kontrollen og den etterfølgende åpningen av stien. For å eliminere TOCTOU fullstendig må lesing og skriving på disk erstattes med relative operasjoner basert på filbeskrivere. Dette er en fremtidig oppgradering.

## Tilstandsbuffer

`.msync/`-katalogen i synkroniseringsroten lagrer blokkindekser og synkroniseringsbaselinjer, slik at uendrede filer kan utelates. Tilstandsfilene har en 16 bytes lang kontrollsum. Etter skriving synkroniseres de til disk, og foreldrekatalogen oppdateres. En buffert tilstand ved strømbryt eller avkortning forkastes ved lasting og gjenoppbygges som ved en første synkronisering.

Det er bare tillatt én skriveøkt per katalog om gangen: `.msync/state.lock` overtas med `File::try_lock`, og en annen skribent får umiddelbart en feil. Øvingsmodus oppretter ikke denne katalogen.

## Parametere

### Generelle parametere

- `-a`, `--archive`: Forhåndsinnstilling for arkivsynkronisering, en kompatibilitetsmarkør som aktiverer rekursiv katalogbehandling.
- `-r`, `--recursive`: Skann kataloger rekursivt (aktivert som standard).
- `-z`: Aktiver forhåndsinnstillingen for `zstd`-komprimering under overføring.
- `-v`, `--verbose`: Vis detaljert statistikk om overføringen.
- `-q`, `--quiet`: Undertrykk all utdata som ikke gjelder feil.
- `-P`, `--progress`: Vis telemetri om overføringsfremskritt.
- `-n`, `--dry-run`: Prøv synkroniseringsplanen uten å skrive til eller slette filer på disken.
- `--stall-timeout <SECS>`: Avbryt hvis ingen inkrementelle bytes ankommer eller skrives til disk i løpet av det angitte antallet sekunder (standard `60`; `0` deaktiverer).
- `--exclude <PATTERN>`: Utelat stier som samsvarer med jokertegnmønsteret. Kan angis flere ganger.
- `--subdir <PATH>`: Begrens synkroniseringsområdet til en relativ underkatalog.
- `--no-gitignore`: Ikke les `.gitignore`.
- `--ignore-file <PATH>`: Angi en egen fil med utelatelserregler.
- `--delete`: Synkroniser slettinger til motparten.
- `--conflict <POLICY>`: Konfliktbehandling, enten `newest` (standard) eller `keep-both`.
- `--watch`: Overvåk filsystemet kontinuerlig og synkroniser inkrementelt.

### Overføring og tilkobling

- `-p`, `--ssh-port <PORT>`: Overskriv porten for SSH-tilkoblingen.
- `-i`, `--identity <KEY_PATH>`: Angi en SSH-privatnøkkel. Kan angis flere ganger.
- `--remote-bin <BIN>`: Stien til `msync` som kjøres på fjernmaskinen; standard er `msync`.
- `--strict-host-key <POLICY>`: Policy for SSH-vertsnøkler. Valgene er `accept-new` (standard), `strict` og `insecure`.
- `--tcp-only`: Hopp over UDP-hullslagning og aktiver flerveis TCP-aggregering med [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) via SSH-koordinering.
- `--ports <N>`: Antall samtidige UDP-porter for aggregering, i området `1..=8`. Standard er `4`.
- `--tcp-conns <N>`: Antall samtidige TCP-tilkoblinger ved TCP-fall tilbake eller med `--tcp-only`, i området `1..=6`. Standard er `3`, og alle deler én tilfeldig lytteport.
- `--workers <N>`: Antall beregningstråder. `0` betyr automatisk tilpasning.
- `--no-pin`: Deaktiver CPU-tilknytning til bestemte kjerner.
- `--cc <MODE>`: Modus for trangekontroll, med valgene `highspeed` (standard), `smooth` og `balanced`.
- `--compress <LEVEL>`: `zstd`-nivå, med valgene `auto` (standard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` og `high`.

### Godkjenning og utdata

- `--secret <TEXT>`: Fellesnøkkel for direktemodus.
- `--secret-ro`: Godkjenning med bare-lese-rettigheter.
- `--secret-file <PATH>`: Les fellesnøkkelen fra en fil.
- `--insecure-dev-secret`: Tillat den innebygde utviklingsnøkkelen, kun for lokal testing.
- `--json`: Send overføringstelemetri som JSON.
- `-V`, `--version`: Vis versjonsinformasjon.

### Underkommandoer

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Overvåk katalogen; `--once` tilsvarer `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Send en katalog eller enkeltfil.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Hent til en lokal katalog.
- `sync <LOCAL_DIR> <PEER>`: Toveissynkronisering.
- `probe`: Vis NAT- og grensesnittprofil for maskinen; kan brukes sammen med `--json`.

## Detaljer om ytelsesmålinger

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Kriterium-mikrotest på én maskin (macOS arm64): Én gjennomkjøring med 64 MiB blandet belastning gir omtrent 966 MiB/s med FastCDC + BLAKE3; innsetting av 100 000 flate indeksposter tar omtrent 21,1 ms (4,7 millioner poster/s).

${ ./bench/detail.md }
