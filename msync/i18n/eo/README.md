# Plurpata kreska dosier-sinkronigo

`msync` estas kreska sinkroniga komandlinia ilo destinita por altaj prokrastoj, hazardaj paketaj perdoj kaj interreta direktoria distribuo; ĝi ankaŭ povas uziĝi kiel enmetota biblioteko.

Ĝi per [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) starigas kontrolkanalon kaj aŭtomate lanĉas la ricevilon ĉe la malproksima flanko, poste faras kvarkanalan samtempan penetradan transsendon tra la duŝtata publika reto kaj la superreto; ĉe penetrada malsukceso ĝi revenas al plurvoja TCP-agregado per [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) kaj adaptiĝe esploras la vojan MTU per DPLPMTUD.

La datumflanko uzas FastCDC-kaŝan enhava blokadon, intervalajn resumo-komparojn, nul-RTT kreskan rektan puŝadon kaj senkopian `Bytes`-kadran fluon, adaptiĝe pluvigante `zstd` laŭ la reala linirapideco. La direktoria indekso estas plata ordenita tabelo kun prefiksaj resumo; grandaj dosieroj estas divitaj en blokojn, kaj la BLAKE3-radiko-hako kaj la blokaj resumo estas ĉiuj kalkulitaj dum unu sola diskalegado.

## Rendimento-komparo

${ ./bench/overview.md }

## Instalado

Kaj la kliento kaj la malproksima ricevilo devas samtempe instali `msync`. Se ĝi ne estas instalita ĉe la malproksima flanko, la komandlinio redonas la elir-kodon `127` kaj instal-indicon:

```bash
cargo install msync
```

Kiam oni ĝin integras nur kiel asinkronan kreskan sinkronigan bibliotekon, oni povas malŝalti la defaŭltan `cli`-trajton en `Cargo.toml` (`default-features = false`).

## Uzado

La sintakso de la poziciaj parametroj kongruas kun tiu de oftaj direktoriaj sinkronigiloj. Post la unua starigo de la kontrolkanalo per SSH, ĝi aŭtomate kompletigas la penetradon kaj la samtempan transsendon:

```bash
# Puŝu lokan direktorion al la malproksima flanko
msync -avz ./src user@host:/srv/assets

# Antaŭrigardu la kreskan planon kaj ekskludu taglibrojn kaj provizorajn dosierojn
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Tiru el la malproksima flanko al la loka direktorio
msync -avz user@host:/srv/assets ./dst
```

En rekta konekta reĝimo la malproksima flanko aŭskultas plurajn UDP-pordojn; la kliento bezonas nur unu eniradreson, kaj dum la manŝakado la konektoj aŭtomate etendiĝas al ĉiuj pordoj:

```bash
# Aŭskulto ĉe la malproksima flanko; :0 lasas la sistemon asigni pordon kaj fiksas ĝin inter sesioj
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Puŝu, tiru aŭ sinkronigu ambaŭdirekte
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Ekzamenu la lokan NAT-tipon kaj la kandidatajn adresojn de la duŝtata/superreta reto
msync probe
msync probe --json
```

### Enmetota biblioteko

```rust
//! Demonstro pri uzado de `StandaloneSecretAuth`, `bind_listener`, `serve_conn` kaj `run_pull` en unufadena `hio`-tempiga medio por fari lokan revenpontan tiron kaj sinkronigon.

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

## Sekureco

Rekta UDP/TCP-reĝimo nepre postulas kundividitan ŝlosilon (`--secret` aŭ `--secret-file`); ĉia foresto tuj kaŭzas eraron kaj eliron, sen reveno al la enkonstruita defaŭlta valoro. Nur por lokaj testoj oni povas uzi `--insecure-dev-secret`. Se biblioteka voko ne agordas `SyncConfig::session_key`, ĝi eldonas averton kaj uzas publikan disvolvan ŝlosilon; en produktada medio oni nepre devas eksplicite transdoni ĝin.

La datumflanko derivas direktaĵan AES-256-GCM-ĉifradon laŭ la sesia ŝlosilo, faras paketaĵan kontrolon kaj repelprotekton; manipulitaj aŭ falsitaj kontrolkadroj estas rifuzataj jam en la malkreada fazo. Ŝlosiloj estas maskitaj en `Debug`-eligo kaj nuligitaj ĉe liberigo.

La analizo de skribataj vojoj ankras la dosier-deskrivilon de la sinkroniga raddirektorio: ĉe Linux oni antaŭe uzas `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; ĉe aliaj Unix-sistemoj oni paŝe kontrolas per `O_NOFOLLOW`, por malhelpi eskapon per simbola ligo. Tamen inter la kontrolado kaj la posta voje-malfermo ankoraŭ ekzistas konkurenca anstataŭiga fenestro. Por tute forigi TOCTOU la diskaj legadoj kaj skriboj devus esti transformitaj al plene fd-relativaj operacioj; tio estas posta modifcelo.

## Stato-kacheco

La subdirektorio `.msync/` en la sinkroniga raddirektorio konservas la blokajn indeksojn kaj la sinkronigan bazlinion, por preterlasi nemodifitajn dosierojn. La statdosiero havas 16-bajan kontrolan finmarkon; post skribo ĝi estas sinkronigita al disko kaj la patra direktorio estas ĝisdatigita. Kacheco interrompita pro elektra malŝalto aŭ truncado estas forĵetata dum ŝarĝado kaj rekonstruata kiel unua sinkronigo.

En la sama direktorio estas permesata nur unu skriba sesio samtempe: `.msync/state.lock` estas okupata per `File::try_lock`, kaj la dua skribanto tuj ricevas eraron. Ekzerc-reĝimo ne kreas tiun direktorion.

## Parametroj

### Ĝeneralaj parametroj

- `-a`, `--archive`: arkiva sinkroniga antaŭagordo, kongrua modula markilo; aktivigas rekursian direktorian traserĉadon.
- `-r`, `--recursive`: Rekureca skanado de direktorioj (ŝaltita defaŭlte).
- `-z`: Ŝaltas la `zstd`-kunpremantaŭagordon por transigo.
- `-v`, `--verbose`: Montras detalan transigstatistikon.
- `-q`, `--quiet`: Supresas ĉian eldonon krom erarojn.
- `-P`, `--progress`: Montras transigan progres-telemetrion.
- `-n`, `--dry-run`: Provosinkronigas la planon, sen skribi aŭ forigi dosierojn sur la disko.
- `--stall-timeout <SECS>`: Ĉesigo se neniu krombajto alvenas aŭ skribiĝas dum la indikitaj sekundoj (defaŭlte `60`, `0` malŝaltas).
- `--exclude <PATTERN>`: Ekskludas vojojn laŭ ŝablono kun ĝeneraligiloj, povas esti ripetata.
- `--subdir <PATH>`: Limigas la sinkronigan gamon al la relativa subdirektorio.
- `--no-gitignore`: Ne legas `.gitignore`.
- `--ignore-file <PATH>`: Specifas propran dosieron de ignor-reguloj.
- `--delete`: Sinkronigas forigojn al la malproksima flanko.
- `--conflict <POLICY>`: Konflikto-arbitrado, eblas `newest` (defaŭlte) aŭ `keep-both`.
- `--watch`: Kontinue monitoras ŝanĝojn de la dosiersistemo kaj faras inkrementajn sinkronigojn.

### Transigo kaj konekto

- `-p`, `--ssh-port <PORT>`: Superregas la SSH-konektan havenon.
- `-i`, `--identity <KEY_PATH>`: Specifas SSH-privatan ŝlosilon, povas esti ripetata.
- `--remote-bin <BIN>`: Vojo al `msync` rulumata malproksime, defaŭlte `msync`.
- `--strict-host-key <POLICY>`: Politiko pri SSH-gastuŝlosiloj, eblas `accept-new` (defaŭlte), `strict`, `insecure`.
- `--tcp-only`: Trapas UDP-tranĉadon kaj, per SSH-koordinado, aktivigas plurvojan TCP-agregadon de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: Nombro da samtempaj UDP-havenoj por agregado, intervalo `1..=8`, defaŭlte `4`.
- `--tcp-conns <N>`: Nombro da samtempaj TCP-konektoj en TCP-rezervo aŭ sub `--tcp-only`, intervalo `1..=6`, defaŭlte `3`, kun unu komuna hazarda aŭkultena haveno.
- `--workers <N>`: Nombro da komputaj fadenoj, `0` estas aŭtomata asigno.
- `--no-pin`: Malŝaltas la CPU-kernafinecon.
- `--cc <MODE>`: Reĝimo de congestokontrolo; elektindas `highspeed` (defaŭlta), `smooth`, `balanced`。
- `--compress <LEVEL>`: Nivelo de `zstd`; elektindas `auto` (defaŭlta), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`。

### Aŭtentigo kaj eligo

- `--secret <TEXT>`: Komuna ŝlosilo por rektaj konektoj。
- `--secret-ro`: Aŭtentigo per nur-legaj rajtoj。
- `--secret-file <PATH>`: Legi la komunan ŝlosilon el dosiero。
- `--insecure-dev-secret`: Permesi enkonstruitajn evoluigajn ŝlosilojn; nur por loka testado。
- `--json`: Eldoni transsendajn telementojn en JSON。
- `-V`, `--version`: Montri versiajn informojn。

### Subkomandoj

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Aŭskulti direktorion; `--once` estas ekvivalenta al `--max-sessions 1`。
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Puŝi direktorion aŭ unu dosieron。
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Eltiri en lokan direktorion。
- `sync <LOCAL_DIR> <PEER>`: Duflanka sinkronigo。
- `probe`: Eldoni profilon de la loka NAT kaj interfaĉoj; uzeblas kune kun `--json`。

## Detaloj de rendimentaj testoj

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Unumaŝina Criterion-mikroreferenco (macOS arm64): unuopa trairado de 64 MiB da miksa ŝarĝo per FastCDC + BLAKE3 atingas proks. 966 MiB/s; enmeto de 100 000 plataj indeksoj daŭras proks. 21,1 ms (4,7 M da enmetoj/s)。

${ ./bench/detail.md }
