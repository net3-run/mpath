# Hevparvekirina zêdekirî ya pelan bi gelek rêyan

`msync` amûreke rêza fermanan e ji bo hevparvekirina zêdekirî ya pelan, li hûrûjiya bilind, windabûna rasthatî ya pakêtan û belavkirina peldankên li ser torên cuda; herwiha dikare wek pirtûkxaneyeke entegrekirî jî were bikaranîn.

Bi [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) kanaleke kontrolê ava dike û li aliyê dûr wergihênerê bixweber dest pê dike; bi rêya çar kanalên tora giştî ya du-stack û tora serhêl, derbasbûna hevdem a derbasbûnê dike. Dema derbasbûn têk diçe, vedigere ber [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ji bo berhevkirina gelek TCPyan û bi DPLPMTUD MTU-ya rêyê bi awayekî adaptevî vedikole.

Di aliyê daneyan de, FastCDC ji bo parçekirina naverokê, berawirdkirina kurtasîyên navberan, şandina rasterast a zêdekirî ya bê RTT û herikîna çarçoveyên `Bytes` a bê kopîkirin tê bikaranîn; `zstd` jî li gorî leza rastîn a xetê bi awayekî adaptevî tê derbaskirin. Nivîskara peldankê ji tabeleke rêzkirî ya rast û kurtasîyên pêşgir pêk tê; parçekirina pelên mezin, hasha kokê ya BLAKE3 û kurtasîyên parçeyan hemû di heman xwendina yekem a dîskê de tên temamkirin.

## Berawirdkirina performansê

${ ./bench/overview.md }

## Danûstandin

Divê `msync` hem li ser xerîdar û hem jî li ser wergihênera dûr were danûstandin. Heke li aliyê dûr nehatibe danûstandin, rêza fermanan koda derketinê `127` û peyama danûstandinê vedigere:

```bash
cargo install msync
```

Heke tenê wek pirtûkxaneya hevparvekirina zêdekirî ya asînkron were entegrekirin, dikare di `Cargo.toml` de taybetmendiya standard a `cli` were vemirandin (`default-features = false`).

## Bikaranîn

Syntaxa parametreyên cihê bi amûrên hevparvekirina peldankê yên gelemperî re yek e. Piştî ku cara yekem bi SSH kanaleke kontrolê tê avakirin, derbasbûna hevdem bixweber tê temamkirin:

```bash
# Peldanka herêmî bişîne aliyê dûr
msync -avz ./src user@host:/srv/assets

# Plana zêdekirî pêşdîtin bike û pelên tomarkirinê û demkî derxe
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Ji peldanka dûr bikişîne peldanka herêmî
msync -avz user@host:/srv/assets ./dst
```

Di moda têkiliya rasterast de, aliyê dûr li ser gelek portên UDP guhdarî dike; xerîdar tenê hewceyê yek navnîşana têketinê ye, û di qonaxa destpêkirinê de bixweber hemû port tên berfirehkirin:

```bash
# Guhdarîkirina aliyê dûr; :0 destnîşankirina portê ji aliyê pergalê ve dike û di navbera civînên cuda de wê sabît dihêle
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Şandin, kişandin an jî hevparvekirina dualî
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Cureya NAT-a makîneya herêmî û navnîşanên namzet ên du-stack/pora serhêl vedikole
msync probe
msync probe --json
```

### Pirtûkxaneya entegrekirî

```rust
//! Nîşandanek e ku di hawîrdoreke `hio` ya yek-têlî de bi `StandaloneSecretAuth`, `bind_listener`, `serve_conn` û `run_pull` hevparvekirina kişandinê ya herêmî tê kirin.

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

## Ewlekariyê

Di modên UDP/TCP yên têkiliya rasterast de divê mifteya hevpar were peyda kirin (`--secret` an `--secret-file`); heke tune be, rasterast xeletî tê dayîn û derketin tê kirin, êdî vegera li ser nirxa standard a hundirîn nayê kirin. Tenê ji bo ceribandina herêmî dikare `--insecure-dev-secret` were bikaranîn. Heke di bangkirina pirtûkxaneyê de `SyncConfig::session_key` nehatibe danîn, hişyariyek tê dayîn û mifteya pêşdebirina vekirî tê bikaranîn; di hawîrdora hilberînê de divê bi awayekî eşkere were derbas kirin.

Di aliyê daneyan de, ji mifteya civînê AES-256-GCM-a aliyî tê derxistin; her pakêt tê kontrolkirin û li dijî dubarekirinê tê parastin. Çarçoveyên kontrolê yên têkçûyî an sextekirî di qonaxa şîfreşikandinê de tên redkirin. Mifte di derana `Debug` de tê veşartin û dema tê berdan bi sifir tê kirin.

Analîzkirina rêya nivîsandina li ser dîskê bi desendera pelê ya peldanka kokê ya hevparvekirinê wek xalê referansê bi kar tîne: li Linuxê pêşî `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` tê bikaranîn; li pergalên din ên Unixê, `O_NOFOLLOW` gav bi gav tê kontrolkirin, da ku derketina bi lînkên sembolîk were astengkirin. Di navbera kontrolkirinê û vekirina paşîn a li gorî rêyê de hîn jî derfeta guhertina hevdem heye; ji bo rakirina tam a TOCTOU, divê xwendin û nivîsandina li ser dîskê bi tevahî veguherin operasyonên nisbî yên li ser fd-yê. Ev yek ji bo guhertinên paşîn e.

## Hafîzkirina rewşê

`.msync/` di peldanka kokê ya hevparvekirinê de nîşanderên parçeyan û xeta bingehîn a hevparvekirinê diparêze, da ku pelên neguherandî bên derbaskirin. Pelên rewşê xwedî dawiyek kontrolê ya 16-byte in; piştî nivîsandinê, ew bi hevparvekirinê li ser dîskê tên danîn û peldanka dêbav tê nûkirin. Hafîzeya ku ji ber qutbûna elektrîkê an jî qutbûna pelê tê windakirin, dema tê barkirin tê avêtin û ji nû ve wek hevparvekirina yekem tê avakirin.

Di heman peldankê de tenê yek civîna nivîsandinê destûrdayî ye: `.msync/state.lock` bi `File::try_lock` tê dagirkirin û nivîskarê duyem rasterast xeletî distîne. Di moda pratîkê de ev peldank nayê afirandin.

## Parametre

### Parametreyên giştî

- `-a`, `--archive`: Rêkxistina standard a hevparvekirina arşîvê; nîşana hevgirtî ye û gerandina peldankê çalak dike.
- `-r`, `--recursive`: Peldank bi awayekî gerandî vedikole (bi standard ve çalak e).
- `-z`: Rêkxistina standard a kompresyona veguhastinê ya `zstd` çalak dike.
- `-v`, `--verbose`: Agahiyên berfireh ên statîstîkên veguhastinê derdixe.
- `-q`, `--quiet`: Derana ne-şikestî kêm dike.
- `-P`, `--progress`: Telemetriya pêşveçûna veguhastinê derdixe.
- `-n`, `--dry-run`: Plana hevparvekirinê pratîk dike, lê pelên dîskê nadinivîse an jî nadele.
- `--stall-timeout <SECS>`: Heke ji bo hejmareke diyarkirî ya saniyeyan tu byteya zêdekirî negihîje an jî nivîsandina li ser dîskê dereng bimîne, pêvajoyê rawestîne (bi standard `60`; `0` vemirandî ye).
- `--exclude <PATTERN>`: Rêyan li gorî şablonên jêhatî derdixe; dikare çend caran were diyarkirin.
- `--subdir <PATH>`: Cihê hevparvekirinê bi peldankekê ya nisbî sînordar dike.
- `--no-gitignore`: `.gitignore` naxwîne.
- `--ignore-file <PATH>`: Fîleke qaîdeyên paşguhkirinê ya kesane diyar dike.
- `--delete`: Operasyonên jêbirinê li aliyê din jî hevpar dike.
- `--conflict <POLICY>`: Biryara nakokiyê; `newest` (bi standard) an `keep-both` hilbijêre.
- `--watch`: Guhertinên pergala pelan bi berdewamî dişopîne û bi awayekî zêdekirî hevpar dike.

### Veguhastin û têkiliyê

- `-p`, `--ssh-port <PORT>`: Porta têkiliya SSH diguherîne.
- `-i`, `--identity <KEY_PATH>`: Mifteya taybet a SSH diyar dike; dikare çend caran were diyarkirin.
- `--remote-bin <BIN>`: Rêya `msync` ya ku li aliyê dûr tê xebitandin; bi standard `msync` e.
- `--strict-host-key <POLICY>`: Siyaseta mifteya hostê ya SSH; `accept-new` (bi standard), `strict` an `insecure` hilbijêre.
- `--tcp-only`: Derbasbûna UDP derbas dike û bi koordînasyona SSH, berhevkirina gelek TCP ya [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) çalak dike.
- `--ports <N>`: Hejmara portên UDP yên hevdem ji bo berhevkirinê; di navbera `1..=8` de ye, bi standard `4` e.
- `--tcp-conns <N>`: Hejmara têkiliyên TCP yên hevdem di vegera TCP an jî moda `--tcp-only` de; di navbera `1..=6` de ye, bi standard `3` e û hemû portên guhdarî yên tesadufî parve dike.
- `--workers <N>`: Hejmara têlên hesabkirinê; `0` ji bo veqetandina xweber e.
- `--no-pin`: Girêdana têlê bi navendên CPU-yê vemirîne.
- `--cc <MODE>`: Moda kontrola tîrêjiyê, hilbijartinên pêkan `highspeed` (bixweber), `smooth`, `balanced` in.
- `--compress <LEVEL>`: Asta `zstd`, hilbijartinên pêkan `auto` (bixweber), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high` in.

### Sernasîn û derxistin

- `--secret <TEXT>`: Makîneya hevpar a moda têkiliya rasterast.
- `--secret-ro`: Sernasîn bi destûrên tenê-xwendinê.
- `--secret-file <PATH>`: Makîneya hevpar ji pelê bixwîne.
- `--insecure-dev-secret`: Destûrê bide makîneya pêşxistinê ya hundirîn; tenê ji bo ceribandinên herêmî.
- `--json`: Telemetriya veguhastinê bi JSON derxe.
- `-V`, `--version`: Agahiyên guhertoyê nîşan bide.

### Fermanên bindest

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Peldanka bihîst; `--once` bi `--max-sessions 1` re wekhev e.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Peldanka an pelê yekane bişîne.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Ji peldanka dûr bikişîne nav peldanka herêmî.
- `sync <LOCAL_DIR> <PEER>`: Bi awayekî herdualî hevaheng bike.
- `probe`: Nexşeya NAT û navgîniya cihî derxe; dikare bi `--json` re were bikaranîn.

## Hûrguliyên nirxandina performansê

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Benchmarka biçûk a Criterionê ya yek-cîhî (macOS arm64): di yek derbasbûna barê tevlihev ê 64 MiB de, FastCDC + BLAKE3 nêzîkî 966 MiB/s; têxistina 100 hezar nîşanderên rast-rêz nêzîkî 21.1 ms digire (4.7 M perçe/s).

${ ./bench/detail.md }
