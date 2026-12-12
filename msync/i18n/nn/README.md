# Inkrementell filsynkronisering via fleire ruter

`msync` er eit kommandolinjeverktøy for inkrementell synkronisering, laga for høg forseinking, tilfeldig pakketap og katalogdistribusjon på tvers av nettverk. Det kan òg brukast som eit innebygd bibliotek.

Det opprettar ein kontrollkanal via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) og startar automatisk mottakaren på fjernmaskina. Deretter opnar det samstundes fire kanalar gjennom både dobbeltstakks offentlege nettverk og overliggjande nettverk for kanalarmaking og overføring. Dersom kanalarmakinga mislykkast, går det over til fleirvegssamling med TCP via [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og nyttar DPLPMTUD til adaptivt å måle rutens MTU.

På datanivå nyttar det FastCDC for innhaldsblokkering, samanlikning av områdesummari, inkrementell direkteoverføring med null RTT og nullkopierte `Bytes`-rammestrøymar, og tilpassar transparent `zstd`-overføring til den faktiske linjefarten. Katalogindeksen er ei flat, sortert tabell med prefikssummari. Blokkering av store filer, BLAKE3-rotshasjar og blokksummari blir alle utførte i éin og same gjennomlesing av disken.

## Samanlikning av yting

${ ./bench/overview.md }

## Installasjon

Både klienten og mottakaren på fjernmaskina må ha `msync` installert. Dersom det ikkje er installert på fjernmaskina, returnerer kommandolinja utgangskode `127` og ein installasjonsmelding:

```bash
cargo install msync
```

Når det berre integrerast som eit bibliotek for asynkron inkrementell synkronisering, kan ein slå av standardfunksjonen `cli` i `Cargo.toml` med `default-features = false`.

## Bruk

Syntaksen for posisjonsparametrar er den same som for vanlege katalogsynkroniseringsverktøy. Etter at kontrollkanalen først er oppretta via SSH, blir kanalarmakinga og den samtidige overføringa utførte automatisk:

```bash
# Last opp den lokale katalogen til fjernmaskina
msync -avz ./src user@host:/srv/assets

# Forhandsvis inkrementelle planar og utelat logg- og mellombelse filer
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Hent frå fjernmaskina til den lokale katalogen
msync -avz user@host:/srv/assets ./dst
```

I direktemodus lyttar fjernmaskina på fleire UDP-portar. Klienten treng berre éi inngangsadresse, og under handhevinga blir tilkoplinga automatisk utvida til alle portane:

```bash
# Lytt på fjernmaskina; :0 lèt systemet tildele ein port og halde han fast mellom øktene
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Last opp, henta eller synkroniser begge vegar
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Mål NAT-type for lokalmaskina og kandidatar for dobbeltstakk/overliggjande nettverk
msync probe
msync probe --json
```

### Innebygd bibliotek

```rust
//! Døme på korleis ein nyttar `StandaloneSecretAuth`, `bind_listener`, `serve_conn` og `run_pull` til å synkronisere lokalt via loopback i ein eintråda `hio`-køyrer.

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

## Sikkerheit

I direkte UDP/TCP-modus må ein oppgi ein delt nøkkel (`--secret` eller `--secret-file`). Dersom det manglar, blir det rapportert feil og programmet avslutta utan å gå tilbake til den innebygde standardverdien. Berre for lokal testing kan ein bruke `--insecure-dev-secret`. Dersom ein bibliotekkall ikkje set `SyncConfig::session_key`, blir det vist ein åtvaring og ein open utviklingsnøkkel brukt. I produksjonsmiljø må ein uttrykkeleg overføre ein nøkkel.

På datanivå blir AES-256-GCM kryptering avleidd frå øktnøkkelen og brukt retningsspesifikt. Kvar pakke blir kontrollert, og systemet vernar mot gjenspeling. Manipulerte eller forfalska kontrollrammer blir avviste allereie under dekrypteringa. Nøklar blir maskerte i `Debug`-utdata og nullstilt ved frigjering.

Ved oppløysing av stiar til disk blir filskildaren til synkroniseringsrota brukt som forankring: På Linux prioriterer ein `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, medan andre Unix-system stegvis nyttar `O_NOFOLLOW` for kontroll, for å hindre at symboliske lenkjer slepp seg ut. Det finst framleis eit samtidig tidsvindauge for utskifting mellom kontrollen og den seinare opninga av stien. For å fjerne TOCTOU heilt må lesing og skriving til disk erstattast med fullstende filskildarar-relative operasjonar. Dette er ei framtidig endring.

## Tilstands-cache

`.msync/`-katalogen i synkroniseringsrota lagrer blokkindeksar og synkroniseringsgrunnlinjer, slik at uendra filer kan hoppast over. Tilstandsfilene har ei kontrollsum på 16 byte i slutten. Etter skriving blir dei synkroniserte til disk, og overordna katalog blir oppdatert. Caching som blir avbroten av straumtap eller trunkering, blir kasta ved lasting og bygd opp på nytt som ved ei førstegongsynkronisering.

Berre éi skriveøkt er tillaten i same katalog om gongen: `.msync/state.lock` blir overtatt med `File::try_lock`, og ein andre skribent får straks ein feil. Dry-run-modus opprettar ikkje denne katalogen.

## Parametrar

### Felles parametrar

- `-a`, `--archive`: Førehandsinnstilling for arkivsynkronisering. Eit kompatibilitetsmerke som aktiverer rekursiv katalogsynkronisering.
- `-r`, `--recursive`: Skann katalogar rekursivt (aktivert som standard).
- `-z`: Aktiverer førehandsinnstillinga for `zstd`-komprimering under overføring.
- `-v`, `--verbose`: Vis detaljert statistikk over overføringa.
- `-q`, `--quiet`: Undertrykk ikkje-feilrelatert utdata.
- `-P`, `--progress`: Vis telemetri om framdrift i overføringa.
- `-n`, `--dry-run`: Prøv synkroniseringsplanen utan å skrive eller slette filer på disk.
- `--stall-timeout <SECS>`: Avbryt dersom ingen inkrementelle byte kjem inn eller ingenting blir skrive til disk i fleire enn det oppgitte talet på sekund (standard `60`; `0` slår av).
- `--exclude <PATTERN>`: Utelat stiar som samsvarar med jokerteikn-mønsteret. Kan oppgjevast fleire gonger.
- `--subdir <PATH>`: Avgrens synkroniseringsområdet til ein relativ underkatalog.
- `--no-gitignore`: Ikkje les `.gitignore`.
- `--ignore-file <PATH>`: Oppgjev ein eigen fil med utelatesreglar.
- `--delete`: Synkroniser slettingar til den andre sida.
- `--conflict <POLICY>`: Avgjere konflikter. Valfrie alternativ er `newest` (standard) eller `keep-both`.
- `--watch`: Halde fram med å lytte etter endringar i filsystemet og synkronisere inkrementelt.

### Overføring og tilkopling

- `-p`, `--ssh-port <PORT>`: Overskriv porten for SSH-tilkoplinga.
- `-i`, `--identity <KEY_PATH>`: Oppgjev ein SSH-privatnøkkel. Kan oppgjevast fleire gonger.
- `--remote-bin <BIN>`: Stien til `msync` som blir køyrt på fjernmaskina. Standard er `msync`.
- `--strict-host-key <POLICY>`: Policy for SSH-verdsnøkler. Valfrie alternativ er `accept-new` (standard), `strict` eller `insecure`.
- `--tcp-only`: Hopp over UDP-kanalarmaking og aktiver fleirvegssamling med TCP via [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) gjennom SSH-koordinering.
- `--ports <N>`: Talet på samtidige UDP-portar for samling, i intervallet `1..=8`. Standard er `4`.
- `--tcp-conns <N>`: Talet på samtidige TCP-tilkoplingar ved TCP-tilbakeslag eller med `--tcp-only`, i intervallet `1..=6`. Standard er `3`, og alle deler éin tilfeldig lytteport.
- `--workers <N>`: Talet på reknetrådar. `0` tyder automatisk tilordning.
- `--no-pin`: Slå av CPU-affinitet til bestemte kjernar.
- `--cc <MODE>`: modus for overbelastningskontroll; valfrie alternativ er `highspeed` (standard), `smooth` og `balanced`.
- `--compress <LEVEL>`: zstd-nivå; valfrie alternativ er `auto` (standard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` og `high`.

### Godkjenning og utdata

- `--secret <TEXT>`: felles nøkkel for direktemodus.
- `--secret-ro`: godkjenning med berre leseadgang.
- `--secret-file <PATH>`: les den felles nøkkelen frå ein fil.
- `--insecure-dev-secret`: tillat den innebygde utviklingsnøkkelen, berre for lokal testing.
- `--json`: send overføringstelemetri i JSON-format.
- `-V`, `--version`: vis versjonsinformasjon.

### Underkommandoar

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: tjen ein katalog; `--once` svarar til `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: send ein katalog eller ein enkeltfil.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: henta til ein lokal katalog.
- `sync <LOCAL_DIR> <PEER>`: tovegs synkronisering.
- `probe`: vis NAT- og grensesnittprofil for den lokale maskina; kan brukast saman med `--json`.

## Detaljert ytelsesmåling

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Einmaskins mikrobenchmark med Criterion (macOS arm64): éin gjennomløping med 64 MiB blanda belastning, FastCDC + BLAKE3, gjev om lag 966 MiB/s; innsetting av 100 000 flate indekspostar tek om lag 21,1 ms (4,7 M postar/s).

${ ./bench/detail.md }
