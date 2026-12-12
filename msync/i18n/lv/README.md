# Daudzceļu inkrementālā failu sinhronizācija

`msync` ir inkrementālās sinhronizācijas komandrindas rīks, kas paredzēts darbam ar lielu aizturi, nejaušiem pakotņu zudumiem un direktoriu izplatīšanu dažādos tīklos; to var izmantot arī kā iestrādājamo bibliotēku.

Tas izmanto [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh), lai izveidotu vadības kanālu un attālinātajā galā automātiski palaistu saņēmēju, pēc tam vienlaikus veicot caururbšanas pārraidi četros kanālos — divstāvu publiskā tīkla un pārklājuma tīkla ceļā. Ja caururbšana neizdodas, tiek izmantots [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ar vairāku TCP kanālu apvienošanu, turklāt DPLPMTUD adaptīvi nosaka ceļa MTU。

Datu pārraides slānī tiek izmantoti FastCDC satura bloķēšana, diapazona kopsavilkumu salīdzināšana, tieša inkrementālā nodošana ar nulles RTT un bezkopēšanas `Bytes` kadru plūsma; `zstd` caurspīdīgā kompresija tiek adaptīvi pielāgota faktiskajam pārraides ātrumam. Direktoriu indekss ir plakans, noregulēts saraksts ar prefiksu kopsavilkumiem; lielu failu bloķēšana, BLAKE3 saknes hašvērtības un bloku kopsavilkumi tiek aprēķināti vienā diska lasīšanas piegājienā.

## Veiktspējas salīdzinājums

${ ./bench/overview.md }

## Instalēšana

`msync` jāinstalē gan klientā, gan attālinātajā saņēmējā. Ja attālinātajā galā tas nav instalēts, komandrinda atgriež iziešanas kodu `127` un parāda norādījumus instalēšanai:

```bash
cargo install msync
```

Ja bibliotēka tiek integrēta tikai kā asinhronas inkrementālās sinhronizācijas modulis, `Cargo.toml` var atspējot noklusējuma `cli` funkcionalitāti, norādot `default-features = false`.

## Izmantošana

Vieta parametru sintakse atbilst izplatīto direktoriju sinhronizācijas rīku sintaksei. Pēc pirmās vadības kanāla izveides ar SSH tiek automātiski pabeigta caururbšana un sākta paralēlā pārraide:

```bash
# Vietējās direktorijas nosūtīšana uz attālināto galu
msync -avz ./src user@host:/srv/assets

# Inkrementālās plāna priekšskatīšana un žurnālu un pagaidu failu izslēgšana
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Failu lejupielāde no attālinātā gala vietējā direktorijā
msync -avz user@host:/srv/assets ./dst
```

Tiešās savienojuma režīmā attālinātais gals klausās vairākos UDP pieslēgvietās, un klientam nepieciešama tikai viena sākuma adrese; sasaistes laikā visi pārējie pieslēgvietu adresi tiek automātiski pievienoti:

```bash
# Klausīšanās attālinātajā galā; :0 nozīmē, ka pieslēgvietu piešķir sistēma un tā paliek nemainīga starp sesijām
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Nosūtīšana, lejupielāde vai divvirzienu sinhronizācija
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Vietējā NAT tipa un abpusējā publiskā tīkla/pārklājuma tīkla kandidātaprises noteikšana
msync probe
msync probe --json
```

### Iestrādājamā bibliotēka

```rust
//! Demonstrācija, kā vienviru `hio` izpildlaikā ar `StandaloneSecretAuth`, `bind_listener`, `serve_conn` un `run_pull` veikt lokālas cilpas failu lejupielādes sinhronizāciju.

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

## Drošība

Tiešās UDP/TCP savienojuma režīmā obligāti jānorāda koplietota atslēga (`--secret` vai `--secret-file`). Ja tā nav norādīta, programma nekavējoties ziņo par kļūdu un iziet, vairs nemēģinot izmantot iekšējo noklusējuma vērtību. Tikai lokāliem testiem pieļaujami `--insecure-dev-secret`. Ja bibliotēkas izsaukumā nav iestatīts `SyncConfig::session_key`, tiek parādīts brīdinājums un izmantota publiskā izstrādes atslēga; ražošanas vidē tā obligāti jānorāda.

Datu pārraides slānī katrai sesijas atslēgai tiek ģenerētas virzienā AES-256-GCM šifrēšanas atslēgas; katrai pakotnei tiek veikta validācija un nodrošināta aizsardzība pret atkārtošanas uzbrukumiem. Izmainīti vai viltoti vadības kadri tiek noraidīti jau dekriptēšanas posmā. Atslēgas tiek maskētas `Debug` izvadē un pēc atbrīvošanas — izdzēstas.

Failu ceļu izšķiršana tiek veikta, izmantojot sinhronizācijas saknes direktorijas faila deskriptoru kā enkuru: Linux prioritāri izmanto `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, bet pārējās Unix sistēmās pakāpeniski tiek pārbaudīts `O_NOFOLLOW`, lai novērstu simbolisko saites izkļūšanu ārpus atļautā apgabala. Starp validāciju un turpmāko faila atvēršanu pēc ceļa joprojām pastāv konkurences loga iespēja. Lai pilnībā novērstu TOCTOU, diska lasīšana un rakstīšana būtu pilnībā jāpārveido par relatīvām operācijām ar faila deskriptoriem; tas ir paredzēts turpmākai pārveidošanai.

## Stāvokļa kešatmiņa

Sinhronizācijas saknes direktorijā esošā `.msync/` mapē tiek saglabāti bloku indeksi un sinhronizācijas bāzes līmenis, lai varētu izlaist nemainītus failus. Stāvokļa failam ir 16 baitu validācijas beigu summa; pēc ierakstīšanas tas tiek sinhronizēts ar disku un atjaunināta vecākdirektorija. Ja strāvas padeve tiek pārtraukta vai fails tiek apcirtts, kešatmiņa tiek izmesta, un stāvoklis tiek atjaunots no jauna, kā pirmās sinhronizācijas laikā.

Vienā direktorijā vienlaikus ir atļauta tikai viena rakstīšanas sesija: `.msync/state.lock` failu pārņem ar `File::try_lock`, un otrais rakstītājs nekavējoties saņem kļūdu. Demonstrācijas režīmā šī direktorija netiek izveidota.

## Parametri

### Vispārīgie parametri

- `-a`, `--archive`: arhīva sinhronizācijas iestatījums; saderības režīma karogs, kas aktivizē direktoriju rekursīvo apstrādi.
- `-r`, `--recursive`: direktorijas rekursīva skenēšana (pēc noklusējuma aktivizēta).
- `-z`: `zstd` pārraides kompresijas iestatījuma aktivizēšana.
- `-v`, `--verbose`: detalizētu pārraides statistikas datu izvade.
- `-q`, `--quiet`: izvades ierobežošana, izņemot kļūdas.
- `-P`, `--progress`: pārraides progresa telemetrijas datu izvade.
- `-n`, `--dry-run`: sinhronizācijas plāna demonstrācija bez failu rakstīšanas vai dzēšanas diskā.
- `--stall-timeout <SECS>`: ja inkrementālie biti netiek saņemti vai ierakstīšana diskā neizdodas ilgāk par norādīto sekunžu skaitu, darbība tiek pārtraukta (noklusējums — `60`, `0` — atspējots).
- `--exclude <PATTERN>`: ceļu izslēgšana, izmantojot cilpas raksturu modeli; parametru var norādīt vairākas reizes.
- `--subdir <PATH>`: sinhronizācijas apgabala ierobežošana ar relatīvu apakšdirektoriju.
- `--no-gitignore`: `.gitignore` nolasīšanas atspējošana.
- `--ignore-file <PATH>`: pielāgotu ignorēšanas noteikumu faila norādīšana.
- `--delete`: dzēšanas darbību sinhronizēšana ar pretējo galu.
- `--conflict <POLICY>`: konfliktu izšķiršanas politika; pieejamas iespējas `newest` (noklusējums) vai `keep-both`.
- `--watch`: nepārtraukta failu sistēmas izmaiņu uzraudzība un inkrementālā sinhronizācija.

### Pārraide un savienojums

- `-p`, `--ssh-port <PORT>`: SSH savienojuma pieslēgvietas pārrakstīšana.
- `-i`, `--identity <KEY_PATH>`: SSH privātās atslēgas norādīšana; parametru var norādīt vairākas reizes.
- `--remote-bin <BIN>`: attālinātajā galā izpildāmā `msync` ceļš; noklusējums — `msync`.
- `--strict-host-key <POLICY>`: SSH hosta atslēgas politika; pieejamas iespējas `accept-new` (noklusējums), `strict` vai `insecure`.
- `--tcp-only`: UDP caururbšanas izlaišana; ar SSH koordināciju tiek aktivizēta [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) vairāku TCP kanālu apvienošana.
- `--ports <N>`: apvienoto paralēlo UDP pieslēgv
- `--tcp-conns <N>`: konkurento TCP savienojumu skaits TCP atkāpšanās vai `--tcp-only` režīmā; diapazons `1..=6`, noklusējums `3`, izmantojot vienu kopīgu nejaušu klausīšanās portu。
- `--workers <N>`: aprēķina virkņu skaits; `0` nozīmē automātiska piešķiršana。
- `--no-pin`: izslēgt CPU kodola afinitāti。
- `--cc <MODE>`: noslodzes kontroles režīms; pieejamie: `highspeed` (noklusējuma), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd` līmenis; pieejamie: `auto` (noklusējuma), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autentifikācija un izvade

- `--secret <TEXT>`: kopīgā atslēga tiešās savienojuma režīmā.
- `--secret-ro`: autentifikācija ar tikai lasāmas tiesībām.
- `--secret-file <PATH>`: kopīgās atslēgas lasīšana no faila.
- `--insecure-dev-secret`: ļauj izmantot iebūvēto izstrādes atslēgu; paredzēts tikai lokāliem testiem.
- `--json`: pārraides telemetrijas izvade JSON formātā.
- `-V`, `--version`: versijas informācijas parādīšana.

### Pakomandas

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: direktorijas uzklausīšana; `--once` ir ekvivalents `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: direktorijas vai atsevišķa faila pārsūtīšana.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: datu lejupielāde lokālajā direktorijā.
- `sync <LOCAL_DIR> <PEER>`: divvirzienu sinhronizācija.
- `probe`: informācijas par lokālā datora NAT un saskarni izvade; var izmantot kopā ar `--json`.

## Veiktspējas testu detaļas

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Vienas iekārtas Criterion mikrotests (macOS arm64): viena 64 MiB jauktās slodzes pārraides cikls ar FastCDC + BLAKE3 sasniedz aptuveni 966 MiB/s; 100 000 plakanā indeksa ierakstu ievietošana aizņem aptuveni 21,1 ms (4,7 M ierakstu/s).

${ ./bench/detail.md }
