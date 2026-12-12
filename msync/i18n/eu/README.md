# Bide anitzeko fitxategi inkrementalen sinkronizazioa

`msync` atzerapen handiko, paketeak ausaz galtzen dituzten sareetako direktorio-banaketarako sinkronizazio inkrementaleko komando-lerroko tresna da, eta liburutegi integragarri gisa ere erabil daiteke.

[mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) bidez kontrol-kanal bat ezartzen du, eta urruneko aldean hartzailea automatikoki abiarazten du; biko IP publikoaren eta gainjartze-sarearen lau kanal bidez aldi berean tunelaketa-transmisioa egiten da; tunelaketa huts egiten duenean, [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) bidezko TCP bide anitzeko agregaziora itzultzen da, eta DPLPMTUD erabiltzen du bidearen MTUa modu egokitzaileraz detektatzeko.

Datu-planoak FastCDC bidezko edukia blokeetan banatzea, tarteen laburpenen konparazioa, zero RTT-ko bultzada inkremental zuzena eta zero-kopiako `Bytes` marken fluxua erabiltzen ditu; benetako linearen abiaduraren arabera, `zstd` transmisio gardenari modu egokitzaileraz egokitzen zaio. Direktorioen indizea taula laua eta ordenatua da, prefijoen laburpenekin; fitxategi handien bloketan banaketa, BLAKE3 erro-hashea eta bloke-laburpenak disko irakurketa berean betetzen dira.

## Errendimendu-konparazioa

${ ./bench/overview.md }

## Instalazioa

Bezeroak eta urruneko hartzaileak `msync` instalatu behar dute. Urruneko aldean ez badago instalatuta, komando-lerroak `127` irteera-kodea eta instalazio-oharra itzultzen ditu:

```bash
cargo install msync
```

Sinkronizazio inkremental asinkronoko liburutegi gisa bakarrik integratzean, `Cargo.toml` fitxategian desaktiba daiteke `cli` ezaugarri lehenetsia (`default-features = false`).

## Erabilera

Kokapen-parametroen sintaxia direktorioak sinkronizatzeko tresna ohikoenaren berdina da. Lehen aldiz SSH bidez kontrol-kanala ezarri ondoren, tunelaketa automatikoki osatzen da eta transmisioa aldi berean hasten da:

```bash
# Tokiko direktorioa urruneko aldera bidaltzea
msync -avz ./src user@host:/srv/assets

# Inkrementuen plana aurreikusteaz gain, logak eta behin-behineko fitxategiak baztertzea
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Urruneko aldetik tokiko direktiora deskargatzea
msync -avz user@host:/srv/assets ./dst
```

Zuzeneko konexio-moduak urruneko aldean hainbat UDP ataka entzuten ditu; bezeroak sarrera-kokaleku bakarra behar du, eta eskuko fasean ataka guztietara automatikoki zabaltzen da:

```bash
# Urruneko entzutea; :0 sistemak ataka esleitzen du eta saioen artean finkatzen du
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Bidaltzea, deskargatzea edo bi noranzkoetako sinkronizazioa
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Tokiko NAT mota eta biko IP/gainjartze-sareko helbide hautagaiak detektatzea
msync probe
msync probe --json
```

### Liburutegi integragarria

```rust
//! Adibide batean erakusten da nola erabili `StandaloneSecretAuth`, `bind_listener`, `serve_conn` eta `run_pull` `hio` runtimen bakarrezko hari batean, tokiko eraztun-itzuliko deskarga-sinkronizazioa egiteko.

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

## Segurtasuna

UDP/TCP zuzeneko konexio-moduek partekatutako gakoa eman behar dute (`--secret` edo `--secret-file`); falta bada, akatsa itzuli eta programa berehala amaitzen da, ez baita eraikitako balio lehenetsera itzuliko. Tokiko probetarako soilik erabil daiteke `--insecure-dev-secret`. Liburutegi-deiek `SyncConfig::session_key` ez badute ezarrita, ohartarazpen bat emango dute eta garapeneko gakoa publikoa erabiliko dute; ekoizpen-inguruneetan argi eta garbi eman behar da.

Datu-planoak saio-gakoaren arabera AES-256-GCM zifratze noranzkoak sortzen ditu; pakete bakoitza egiaztatzen da eta berrabiarazpenen aurkako babesa ematen da. Kontrol-markak aldatu edo faltsutu badira, deskriptu-fasean bertan baztertzen dira. Gakoa `Debug` irteeran maskaratzen da, eta askatzean zeroztatu egiten da.

Diskoan idazteko bideak deskodetzean, sinkronizazioko erro-direktorioaren fitxategi-deskriptorea hartzen da erreferentziatzat: Linuxen `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` lehenesten da; gainerako Unix sistemetan `O_NOFOLLOW` mailaz maila egiaztatzen da, lotura sinbolikoen ihesa eragotziko. Egiaztapenaren eta ondorengo bidearen arabera irekitzearen artean oraindik ordezkapeneko leiho konkurrente bat dago; TOCTOU erabat ezabatzeko, diskoan idazteko eta irakurtzeko eragiketak erabat fd erlatiboen bidez egin beharko lirateke. Hori etorkizuneko aldaketa bat da.

## Egoera-kuxka

Sinkronizazioko erro-direktorioaren barruko `.msync/` direktorioak blokeen indizeak eta sinkronizazio-oinarria gordetzen ditu, aldatu gabeko fitxategiak saltatzeko. Egoera-fitxategiek 16 biteko egiaztapen-amaiera dute; idatzi ondoren, diskoan sinkronizatzen dira eta guraso-direktorioa freskatzen da. Elektrikoa eteteak edo fitxategia mozteak kuxka hondatzen badu, kargatzean baztertzen da, eta lehen sinkronizazioaren arabera berreraikitzen da.

Direktoro berean idazte-saio bakarra baimentzen da aldi berean: `.msync/state.lock` fitxategia `File::try_lock` bidez eskuratzen da, eta bigarren idazleak berehala akatsa jasotzen du. Erreprodukzio-moduan ez da direktorio hori sortzen.

## Parametroak

### Parametro orokorrak

- `-a`, `--archive`: arkibatzeko sinkronizazio-prestaketa; modu bateragarritasuneko markatzailea, eta direktorioen errekursibotasuna aktibatzen du.
- `-r`, `--recursive`: direktorioa modu errekursiboan eskaneatzea (lehenetsita aktibatuta).
- `-z`: `zstd` transmisio-konpresioaren prestaketa aktibatzea.
- `-v`, `--verbose`: transmisio-estatistikaren xehetasunak erakustea.
- `-q`, `--quiet`: ez-hutsegiteko irteerak isilaraztea.
- `-P`, `--progress`: transmisio-progresioaren telemetria erakustea.
- `-n`, `--dry-run`: sinkronizazio-plana erreproduzitzea, diskoan fitxategirik idatzi edo ezabatu gabe.
- `--stall-timeout <SECS>`: inkrementu-byteak iritsi ezin edo diskoan idazteak adierazitako segundoak irauten badu, eragiketa bertan behera uztea (lehenetsita `60`; `0` desaktibatuta).
- `--exclude <PATTERN>`: bideak maskara-eredu baten arabera baztertzea; behin eta berriz zehaztu daiteke.
- `--subdir <PATH>`: sinkronizazio-eremua azpidirektorio erlatibo batera mugatzea.
- `--no-gitignore`: `.gitignore` irakurri ezina.
- `--ignore-file <PATH>`: bazterte-arau pertsonalizatuen fitxategia zehaztea.
- `--delete`: urruneko aldean ezabatze-eragiketak sinkronizatzea.
- `--conflict <POLICY>`: gatazken ebazpen-politika; aukerak `newest` (lehenetsita) edo `keep-both` dira.
- `--watch`: fitxategi-sistemako aldaketak etengabe zaintzea eta sinkronizazio inkrementala egitea.

### Transmisioa eta konexioa

- `-p`, `--ssh-port <PORT>`: SSH konexioaren ataka gainidaztea.
- `-i`, `--identity <KEY_PATH>`: SSH gak pribatua zehaztea; behin eta berriz adieraz daiteke.
- `--remote-bin <BIN>`: urruneko aldean exekutatuko den `msync` bidea; lehenetsita `msync`.
- `--strict-host-key <POLICY>`: SSH ostalari-gakoen politika; aukerak `accept-new` (lehenetsita), `strict` eta `insecure` dira.
- `--tcp-only`: UDP tunelaketa saltatzea, eta SSH bidez koordinatutako [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) TCP bide anitzeko agregazioa aktibatzea.
- `--ports <N>`: agregatzeko aldi bereko UDP ataken kopurua; tartea `1..=8` da, eta lehenetsita `4`.
- `--tcp-conns <N>`: TCP bidezko atzera-egitean edo `--tcp-only` erabiltzean aldi bereko TCP konexioen kopurua; tartea `1..=6` da, eta lehenetsita `3`. Ataka entzile ausazko bakarra partekatzen dute.
- `--workers <N>`: kalkulurako harien kopurua; `0` automatikoki esleitzea adierazten du.
- `--no-pin`: CPU nukleoen afinitatea desaktibatzea.
- `--cc <MODE>`: trinkidura-kontrolaren modua; aukerak: `highspeed` (lehenetsia), `smooth` eta `balanced`.
- `--compress <LEVEL>`: `zstd` maila; aukerak: `auto` (lehenetsia), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` eta `high`.

### Autentifikazioa eta irteera

- `--secret <TEXT>`: zuzeneko modurako partekatutako gakoa.
- `--secret-ro`: irakurketa-baimenarekin autentifikatzea.
- `--secret-file <PATH>`: partekatutako gakoa fitxategi batetik irakurtzea.
- `--insecure-dev-secret`: barneko garapen-gakoa baimentzea; tokiko probetarako soilik.
- `--json`: transmisioaren telemetria JSON formatuan ateratzea.
- `-V`, `--version`: bertsioaren informazioa erakustea.

### Azpikomandoak

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: direktorio bat zaintzea; `--once` aukera `--max-sessions 1`-aren parekoa da.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: direktorio bat edo fitxategi bakarra bidaltzea.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: tokiko direktorio batera deskargatzea.
- `sync <LOCAL_DIR> <PEER>`: bi noranzkoan sinkronizatzea.
- `probe`: gailuaren NATaren eta interfazearen profila erakustea; `--json` aukerarekin erabil daiteke.

## Errendimendu-balorazioaren xehetasunak

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Criterion mikroproba bakarra (macOS arm64): 64 MiB-ko karga mistoko ibilaldi bakarrean, FastCDC + BLAKE3 bidez, 966 MiB/s inguru; 100.000 indize-elementu lauk sartzean, 21,1 ms inguru (4,7 M elementu/s).

${ ./bench/detail.md }
