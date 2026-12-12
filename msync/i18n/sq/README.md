# Sinkronizim incremental i skedarëve me shumë rrugë

`msync` është një mjet rreshtor për sinkronizim incremental, i destinuar për vonesa të larta, humbje të rastësishme paketimesh dhe shpërndarje të direktorive nëpër rrjete të ndryshme; mund të përdoret edhe si bibliotekë e integruar.

Ai krijon një kanal kontrolli përmes [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) dhe ngrin automatikisht mbarështuesin në anën e largët, duke realizuar transmetim paralel përmes katër kanaleve të hapura nëpër IPv6/IPv4 publik dhe rrjetin e mbulimit; kur hapja dështon, kthehet te aglomerimi shumërrugor TCP i [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dhe përdor DPLPMTUD për të zbuluar në mënyrë përshtatëse MTU-në e rrugës.

Në shtresën e të dhënave përdor ndarjen e përmbajtjes me FastCDC, krahasimin e përmbledhjeve sipas diapazonit, shtyrjen drejtpërdrejt incrementale me zero RTT dhe rrjedhën e kuadrove `Bytes` pa kopjim, duke përdorur transparentisht `zstd` në mënyrë përshtatëse sipas shpejtësisë reale të linjës. Indeksi i direktorive është një tabelë e rreshtuar e sheshtë me përmbledhje parashtesash; ndarja e skedarëve të mëdhenj, hash-i rrënjë BLAKE3 dhe përmbledhjet e blloqeve përfundojnë të gjitha gjatë një leximi të vetëm të diskut.

## Krahasimi i performancës

${ ./bench/overview.md }

## Instalimi

Si klienti, ashtu edhe mbarështuesi në anën e largët duhet të kenë të instaluar `msync`. Nëse nuk është instaluar në anën e largët, rreshti i komandës kthen kodin e daljes `127` dhe shfaq udhëzimet për instalimin:

```bash
cargo install msync
```

Kur integrohet vetëm si bibliotekë për sinkronizim incremental asinkron, veçoria e parazgjedhur `cli` mund të çaktivizohet në `Cargo.toml` (`default-features = false`).

## Përdorimi

Sintaksa e argumenteve pozicionale është e njëjtë me atë të mjeteve të zakonshme të sinkronizimit të direktorive. Pas krijimit të parë të kanalit të kontrollit përmes SSH-së, hapja e kanaleve dhe transmetimi paralel përfundojnë automatikisht:

```bash
# Ngarkoni direktorinë vendase në anën e largët
msync -avz ./src user@host:/srv/assets

# Parapamje e planit incremental dhe përjashtimi i regjistrimeve e i skedarëve të përkohshëm
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Shkarkoni nga ana e largët në direktorinë vendase
msync -avz user@host:/srv/assets ./dst
```

Në modalitetin e lidhjes së drejtpërdrejtë, ana e largët dëgjon në disa porta UDP; klientit i duhet vetëm një adresë hyrëse, pasi gjatë fazës së dorëzimit lidhjet zgjerohen automatikisht në të gjitha portat:

```bash
# Dëgjimi në anën e largët; :0 i cakton porta sistemit dhe i mban të fiksuara ndërmjet seancave
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Ngarkim, shkarkim ose sinkronizim dypalësh
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Zbulimi i tipit NAT të makinës vendase dhe i adresave kandidate IPv6/IPv4 ose të rrjetit të mbulimit
msync probe
msync probe --json
```

### Bibliotekë e integruar

```rust
//! Shembull që demonstron përdorimin e `StandaloneSecretAuth`, `bind_listener`, `serve_conn` dhe `run_pull` për sinkronizim lokal me tërheqje brenda një rrethuesi `hio` me një varg thirrjesh.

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

## Siguria

Modalitetet e lidhjes së drejtpërdrejtë UDP/TCP duhet të sigurojnë një çelës të përbashkët (`--secret` ose `--secret-file`); në mungesë, programi raporton gabim dhe del menjëherë, pa u kthyer te vlera e paracaktuar e integruar. Për teste vetëm vendase mund të përdoret `--insecure-dev-secret`. Nëse thirrjet e bibliotekës nuk caktojnë `SyncConfig::session_key`, shfaqet një paralajmërim dhe përdoret çelësi publik i zhvillimit; në mjediset prodhuese ai duhet të kalohet shprehimisht.

Në shtresën e të dhënave, AES-256-GCM me drejtim të dallueshëm gjenerohet nga çelësi i seancës; çdo paketë verifikohet veçmas dhe mbrohet nga përsëritja. Kuadrot e kontrollit të ndryshuara ose të falsifikuara refuzohen që gjatë dekodimit. Çelësat maskohen në daljen `Debug` dhe pastrohen kur lirohen.

Zgjidhja e rrugës ku shkruhen të dhënat merr si pikë referimi deskriptorin e skedarit të direktorisë rrënjë të sinkronizimit: në Linux përdoret me përparësi `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, ndërsa në sistemet e tjera Unix verifikohet shkallë-shkallë me `O_NOFOLLOW` për të parandaluar daljen nga rrënjë përmes lidhjeve simbolike. Ndër verifikim dhe hapjen e mëvonshme sipas rrugës mbetet ende një dritare konkurrence për zëvendësim; eliminimi i plotë i TOCTOU kërkon që leximi dhe shkrimi në disk të zëvendësohen me operacione relative me fd, çka përbën një përmirësim të ardhshëm.

## Keshë e gjendjes

Vendndodhja `.msync/` brenda direktorisë rrënjë të sinkronizimit ruan indeksin e blloqeve dhe bazën e sinkronizimit, duke mundësuar anashkalimin e skedarëve të pandryshuar. Skedari i gjendjes përfshin një fundverifikim 16-bajtësh; pas shkrimit, të dhënat sinkronizohen në disk dhe direktoria prindëse përditësohet. Keshët e prera ose të dëmtuara nga humbja e energjisë hidhen gjatë ngarkimit dhe rindërtohen si në sinkronizimin e parë.

Në të njëjtën direktori lejohet vetëm një seancë shkrimi njëkohësisht: `.msync/state.lock` zotërohet me `File::try_lock` dhe shkrimtari i dytë raporton menjëherë gabim. Modaliteti i provës nuk e krijon këtë direktori.

## Parametrat

### Parametrat e përgjithshëm

- `-a`, `--archive`: paracaktim për sinkronizim arkivues, shenjë për modalitetin e përputhshmërisë dhe aktivizim i rekursivitetit të direktorive.
- `-r`, `--recursive`: skanim rekursiv i direktorive (i aktivizuar parazgjedhur).
- `-z`: aktivizon paracaktimin e kompresimit gjatë transmetimit me `zstd`.
- `-v`, `--verbose`: shfaq hollësi statistike të transmetimit.
- `-q`, `--quiet`: fsheh daljen që nuk lidhet me gabime.
- `-P`, `--progress`: shfaq telemetri e përparimit të transmetimit.
- `-n`, `--dry-run`: provon planin e sinkronizimit pa shkruar ose fshirë skedarë në disk.
- `--stall-timeout <SECS>`: ndërpritet transmetimi nëse nuk mbërrijnë byte incrementalë ose shkrimi në disk vonohet më shumë se sekondat e caktuara (parazgjedhur `60`, `0` e çaktivizon).
- `--exclude <PATTERN>`: përjashton rrugë sipas modelit me shenja zëvendësimi; mund të përsëritet.
- `--subdir <PATH>`: kufizon sinkronizimin në një direktori nëntare relative.
- `--no-gitignore`: nuk lexon `.gitignore`.
- `--ignore-file <PATH>`: cakton një skedar të personalizuar me rregulla përjashtimi.
- `--delete`: sinkronizon operacionet e fshirjes me anën e kundërt.
- `--conflict <POLICY>`: zgjidhjen e konflikteve; mund të zgjidhet `newest` (parazgjedhur) ose `keep-both`.
- `--watch`: monitoron vazhdimisht ndryshimet në sistemin e skedarëve dhe i sinkronizon incrementalisht.

### Transmetimi dhe lidhjet

- `-p`, `--ssh-port <PORT>`: zëvendëson portën e lidhjes SSH.
- `-i`, `--identity <KEY_PATH>`: cakton çelësin privat SSH; mund të përsëritet.
- `--remote-bin <BIN>`: rruga e `msync` që ekzekutohet në anën e largët; parazgjedhur `msync`.
- `--strict-host-key <POLICY>`: politika për çelësat e hostit SSH; mund të zgjidhet `accept-new` (parazgjedhur), `strict` ose `insecure`.
- `--tcp-only`: anashkalon hapjen e kanaleve UDP dhe, me koordinim përmes SSH-së, aktivizon aglomerimin shumërrugor TCP të [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: numri i porteve UDP paralele për aglomerim, në intervalin `1..=8`; parazgjedhur `4`.
- `--tcp-conns <N>`: numri i lidhjeve TCP paralele gjatë kthimit në TCP ose në modalitetin `--tcp-only`, në intervalin `1..=6`; parazgjedhur `3`, duke përdorur të gjitha një portë të vetme të dëgjimit të zgjedhur rastësisht.
- `--workers <N>`: numri i vargut të përpunimit; `0` do të thotë caktim automatik.
- `--no-pin`: çaktivizon afinitetin e vargut me bërthamat e CPU-së.
- `--cc <MODE>`: Menaxhimi i ngarkesës, opsionet `highspeed` (parazgjedhur), `smooth`, `balanced`.
- `--compress <LEVEL>`: Niveli `zstd`, opsionet `auto` (parazgjedhur), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autentikimi dhe dalja

- `--secret <TEXT>`: Kyçja e përbashkët për mënyrën e lidhjes direkte.
- `--secret-ro`: Autentikim me leje vetëm leximi.
- `--secret-file <PATH>`: Lexon kyçen e përbashkët nga një skedar.
- `--insecure-dev-secret`: Lejon kyçet e brendshme të zhvillimit, vetëm për testime lokale.
- `--json`: Dhe telemetrinë e transmetimit në format JSON.
- `-V`, `--version`: Shfaq informacionin e versionit.

### Nënkomandat

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Monitoron katalogun; `--once` është ekuivalente me `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Dërgon një katalog ose një skedar të vetëm.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Merr në katalogun lokal.
- `sync <LOCAL_DIR> <PEER>`: Sinkronizim reciprok.
- `probe`: Dhe profilin NAT dhe të interfaseve të këtij kompjutari, mund të kombinohet me `--json`.

## Detajet e vlerësimit të performancës

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Mikrobendhegje individuale Criterion (macOS arm64): 64 MiB ngarkesë e përzier, një kalim i vetëm FastCDC + BLAKE3 rreth 966 MiB/s; 100 mijë futje indeksi të sheshtë rreth 21.1 ms (4.7 M futje/s).

${ ./bench/detail.md }
