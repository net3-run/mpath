# Synkronisering af inkrementelle filer via flere stier

`msync` er et kommandolinjeværktøj til inkrementel synkronisering, målrettet høj latenstid, tilfældig pakketab og distribution af kataloger på tværs af netværk. Det kan også bruges som et indlejret bibliotek.

Det opretter en kontrolkanal via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) og starter automatisk modtageren på fjernsystemet. Derefter udføres parallele tunnelforsøg via fire kanaler over dobbeltstak-publicnetværk og overlaynetværk. Hvis tunnelingen mislykkes, falder det tilbage til [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) med multiplexeret TCP-aggregering og bruger DPLPMTUD til adaptivt at sondere stiens MTU.

Dataplanen anvender FastCDC til indholdsopdeling, sammenligning af intervalresuméer, inkrementel direkte overførsel med nul RTT og nulkopierede `Bytes`-strømme, mens `zstd` gennemblændes adaptivt med den faktiske linjehastighed. Katalogindekset består af en flad, sorteret tabel med præfixresuméer. Store filer opdeles i blokke, og både BLAKE3-rodhashes og blokresuméer beregnes i én enkelt gennemgang af disken.

## Sammenligning af ydeevne

${ ./bench/overview.md }

## Installation

Både klienten og fjernmodtageren skal have `msync` installeret. Hvis det ikke er installeret på fjernsystemet, returnerer kommandolinjen exitkoden `127` sammen med en installationsvejledning:

```bash
cargo install msync
```

Når det kun integreres som et bibliotek til asynkron inkrementel synkronisering, kan standardfunktionen `cli` deaktiveres i `Cargo.toml` med `default-features = false`.

## Brug

Syntaxen for positionsparametre er identisk med den, der anvendes i almindelige værktøjer til katalogsynkronisering. Efter at kontrolkanalen er blevet oprettet via SSH for første gang, gennemføres tunnelingen og den parallele overførsel automatisk:

```bash
# Send det lokale katalog til fjernsystemet
msync -avz ./src user@host:/srv/assets

# Vis det planlagte inkrement og udelad logfiler samt midlertidige filer
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Hent fra fjernsystemet til det lokale katalog
msync -avz user@host:/srv/assets ./dst
```

I direkte tilstand lytter fjernsystemet på flere UDP-porte. Klienten behøver kun én indgangsadresse, og under håndtryksfasen udvides forbindelsen automatisk til alle porte:

```bash
# Lyt på fjernsystemet; :0 lader systemet tildele en port og fastholde den mellem sessioner
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Send, hent eller synkroniser i begge retninger
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Sondr den lokale NAT-type samt kandidadresser for dobbeltstak/overlaynetværk
msync probe
msync probe --json
```

### Indlejret bibliotek

```rust
//! Eksempel på, hvordan man i en enkelttrådet `hio`-kørselsmiljø bruger `StandaloneSecretAuth`, `bind_listener`, `serve_conn` og `run_pull` til at synkronisere lokalt via en loopback-forbindelse.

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

## Sikkerhed

I direkte UDP/TCP-tilstand skal der angives en delt hemmelig nøgle (`--secret` eller `--secret-file`). Mangler den, afsluttes programmet straks med en fejl og falder ikke tilbage til den indbyggede standardværdi. Kun til lokal testning kan `--insecure-dev-secret` bruges. Hvis et biblioteksanrop ikke indstiller `SyncConfig::session_key`, udstedes en advarsel, og den offentlige udviklingsnøgle anvendes. I produktionsmiljøer skal nøglen angives eksplicit.

Dataplanen krypteres med retningsspecifik AES-256-GCM, som afledes af sessionsnøglen. Hver pakke valideres, og der beskyttes mod genafspilning. Manipulerede eller forfalskede kontrolrammer afvises allerede under dekrypteringen. Nøgler maskeres i `Debug`-udskrivninger og nulstilles ved frigivelse.

Fortolkningen af stier til diskplacering bruger filbeskrivelsen for synkroniseringsrodkataloget som ankerpunkt: På Linux prioriteres `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, mens andre Unix-systemer trinvist validerer med `O_NOFOLLOW` for at forhindre udbrydning via symbolske links. Der er stadig et tidsvindue for udskiftning mellem valideringen og den efterfølgende åbning af filen efter sti. For at eliminere TOCTOU fuldstændigt skal diskindlæsning og -skrivning ændres til udelukkende at anvende relative operationer med filbeskrivere. Dette er en kommende ændring.

## Statuscaching

`.msync/`-kataloget i synkroniseringsroden gemmer blokindekser og synkroniseringsbaseline, så uændrede filer kan springes over. Statusfilen har et 16-byte kontroltrailer. Efter skrivning synkroniseres den til disk, og forældrekataloget opdateres. Cachelagrede data, der er blevet ødelagt ved strømafbrydelse eller afkortning, kasseres ved indlæsning og genopbygges som ved en førstegangssynkronisering.

Der tillades kun én skrivende session ad gangen i det samme katalog: `.msync/state.lock` overtages med `File::try_lock`, og en anden skriver får straks en fejl. Demo-tilstand opretter ikke dette katalog.

## Parametre

### Generelle parametre

- `-a`, `--archive`: Forudindstilling til arkivsynkronisering. Et kompatibilitetsmærke, der aktiverer rekursiv katalogbehandling.
- `-r`, `--recursive`: Gennemgå kataloget rekursivt (aktiveret som standard).
- `-z`: Aktiver forudindstillingen for `zstd`-komprimering under overførslen.
- `-v`, `--verbose`: Vis detaljerede overførselsstatistikker.
- `-q`, `--quiet`: Undertryk ikke-fejlrelateret output.
- `-P`, `--progress`: Vis telemetri om overførselsfremskridt.
- `-n`, `--dry-run`: Gennemgå synkroniseringsplanen uden at skrive eller slette filer på disken.
- `--stall-timeout <SECS>`: Afbryd overførslen, hvis der ikke ankommer nogen inkrementelle bytes, eller hvis der ikke sker diskindsats i det angivne antal sekunder (standard `60`; `0` deaktiverer).
- `--exclude <PATTERN>`: Udelad stier baseret på et mønster med jokertegn. Kan angives flere gange.
- `--subdir <PATH>`: Begræns synkroniseringen til et relativt underkatalog.
- `--no-gitignore`: Undlad at læse `.gitignore`.
- `--ignore-file <PATH>`: Angiv en brugerdefineret fil med ignorationsregler.
- `--delete`: Synkroniser sletningsoperationer til modparten.
- `--conflict <POLICY>`: Afgør konflikter med enten `newest` (standard) eller `keep-both`.
- `--watch`: Overvåg løbende filsystemet efter ændringer og synkroniser inkrementelt.

### Overførsel og forbindelse

- `-p`, `--ssh-port <PORT>`: Overskriv porten til SSH-forbindelsen.
- `-i`, `--identity <KEY_PATH>`: Angiv en SSH-privat nøgle. Kan angives flere gange.
- `--remote-bin <BIN>`: Stien til den `msync`-instans, der køres på fjernsystemet. Standard er `msync`.
- `--strict-host-key <POLICY>`: Politik for SSH-værtsnøgler. Valgmuligheder er `accept-new` (standard), `strict` og `insecure`.
- `--tcp-only`: Spring UDP-tunneling over, og aktiver multiplexeret TCP-aggregering via [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) efter koordinering via SSH.
- `--ports <N>`: Antallet af parallele UDP-porte til aggregering. Området er `1..=8`, og standard er `4`.
- `--tcp-conns <N>`: Antallet af parallele TCP-forbindelser ved TCP-fallback eller med `--tcp-only`. Området er `1..=6`, og standard er `3`. Alle forbindelser deler en enkelt tilfældigt valgt lytteport.
- `--workers <N>`: Antallet af beregningstråde. `0` betyder automatisk tildeling.
- `--no-pin`: Deaktiver CPU-binding til bestemte kerner.
- `--cc <MODE>`: Forretningskontroltilstand; mulige værdier er `highspeed` (standard), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd`-niveau; mulige værdier er `auto` (standard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Godkendelse og output

- `--secret <TEXT>`: Fællesnøgle til direkte-forbindelsestilstand.
- `--secret-ro`: Godkendelse med read-only-adgang.
- `--secret-file <PATH>`: Læs fællesnøglen fra en fil.
- `--insecure-dev-secret`: Tillad den indbyggede udviklingsnøgle; kun til lokal test.
- `--json`: Udgiv transporttelemetri som JSON.
- `-V`, `--version`: Vis versionsoplysninger.

### Underkommandoer

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Server et katalog; `--once` svarer til `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Udsend et katalog eller en enkelt fil.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Hent til et lokalt katalog.
- `sync <LOCAL_DIR> <PEER>`: Tvejssynkronisering.
- `probe`: Udgiv en profil af den lokale NAT og netværksgrænseflade; kan kombineres med `--json`.

## Detaljer om ydeevneevaluering

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Enkeltmaskine-mikrobenchmark med Criterion (macOS arm64): 64 MiB blandet belastning, enkelt gennemløb med FastCDC + BLAKE3, ca. 966 MiB/s; indsættelse af 100.000 flade indeksposter ca. 21.1 ms (4.7 mio. poster/s).

${ ./bench/detail.md }
