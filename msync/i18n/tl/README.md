# Multi-path incremental file synchronization

Ang `msync` ay isang command-line tool para sa incremental synchronization na idinisenyo para sa mataas na latency, random na packet loss, at cross-network directory distribution; maaari rin itong gamitin bilang isang embeddable library.

Gumagamit ito ng [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) para magtatag ng control channel at awtomatikong maglunsad ng receiver sa remote; pagkatapos ay sabay-sabay itong nagsasagawa ng traversal sa apat na channel—dual-stack public network at overlay network. Kapag nabigo ang traversal, babalik ito sa multi-TCP aggregation ng [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) at gagamitin ang DPLPMTUD para sa adaptive path MTU probing.

Para sa data plane, ginagamit nito ang FastCDC content chunking, range summary comparison, zero RTT incremental direct push, at zero-copy `Bytes` frame stream, habang adaptive na nagpapasa ng `zstd` ayon sa tunay na line speed. Ang directory index ay isang flat sorted table na may prefix summaries; ang chunking ng malalaking file, BLAKE3 root hash, at chunk summaries ay lahat nakakumpleto sa iisang disk read pass.

## Paghahambing ng performance

${ ./bench/overview.md }

## Pag-install

Kailangang i-install ang `msync` sa client at sa remote receiver. Kung hindi naka-install sa remote, magbabalik ang command line ng exit code `127` kasama ang prompt para sa pag-install:

```bash
cargo install msync
```

Kapag isinasama lamang bilang isang asynchronous incremental synchronization library, maaaring i-disable ang default `cli` feature sa `Cargo.toml` gamit ang `default-features = false`.

## Paggamit

Ang syntax ng positional parameters ay pareho sa karaniwang mga tool para sa directory synchronization. Pagkatapos maitatag ang control channel sa pamamagitan ng SSH sa unang pagkakataon, awtomatikong makakumpleto ang traversal at concurrent transmission:

```bash
# I-push ang lokal na directory sa remote
msync -avz ./src user@host:/srv/assets

# I-preview ang incremental plan at i-exclude ang mga log at temporary file
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# I-pull mula sa remote patungo sa lokal na directory
msync -avz user@host:/srv/assets ./dst
```

Sa direct-connect mode, nakikinig ang remote sa maraming UDP port; isang entry address lamang ang kailangan ng client, at awtomatikong palalawakin ito sa lahat ng port sa panahon ng handshake:

```bash
# Makinig sa remote; :0 ay magtatalaga ng port mula sa system at pananatilihin ito sa pagitan ng mga session
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# I-push, i-pull, o i-synchronize nang two-way
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# I-probe ang NAT type ng lokal na machine at ang mga candidate address para sa dual-stack/overlay network
msync probe
msync probe --json
```

### Embeddable library

```rust
//! Halimbawa ng paggamit ng `StandaloneSecretAuth`, `bind_listener`, `serve_conn`, at `run_pull` sa isang single-threaded `hio` runtime para sa lokal na loopback pull synchronization.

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

## Seguridad

Ang direct-connect UDP/TCP mode ay nangangailangan ng shared secret (`--secret` o `--secret-file`); kung wala nito, agad itong mag-uulat ng error at lalabas, nang hindi na babalik sa built-in default. Para sa lokal na pagsubok lamang, maaaring gamitin ang `--insecure-dev-secret`. Kung hindi itatakda ng library call ang `SyncConfig::session_key`, maglalabas ito ng alerto at gagamitin ang pampublikong development key; sa production environment, dapat itong tahasang ipasa.

Ang data plane ay gumagamit ng direction-specific AES-256-GCM encryption na hinango mula sa session key, na may per-packet verification at replay protection; anumang binago o pekeng control frame ay tinatanggihan sa yugto ng decryption. Ang mga key ay nadedesensitize sa `Debug` output at nire-reset sa zero kapag pinalaya.

Ang path resolution para sa disk write ay gumagamit ng file descriptor ng synchronization root directory bilang anchor: sa Linux, inuuna ang `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; sa ibang Unix system, sunud-sunod na sinusuri gamit ang `O_NOFOLLOW` para maiwasan ang symbol link escape. Mayroon pa ring concurrent replacement window sa pagitan ng verification at ng kasunod na pagbukas ayon sa path; para ganap na maalis ang TOCTOU, kailangang palitan ang disk read/write sa ganap na fd-relative operations—isa itong susunod na gawain.

## State cache

Ang `.msync/` sa ilalim ng synchronization root directory ay nag-iimbak ng chunk index at synchronization baseline para malaktawan ang mga file na hindi nabago. Ang state file ay may 16-byte checksum footer; pagkatapos isulat, isasabay ito sa disk at ia-refresh ang parent directory. Ang cache na naantala dahil sa power loss o na-truncate ay itatapon sa pag-load at muling bubuunin batay sa unang synchronization.

Isang write session lamang ang pinapayagan sa parehong directory sa isang pagkakataon: ang `.msync/state.lock` ay inaagaw gamit ang `File::try_lock`, at ang pangalawang writer ay agad na mag-uulat ng error. Hindi ginagawa ang directory na ito sa dry-run mode.

## Mga parameter

### Mga pangkalahatang parameter

- `-a`, `--archive`: Archive synchronization preset, isang compatibility flag na nag-e-enable ng directory recursion.
- `-r`, `--recursive`: Recursive na pag-scan sa directory (naka-enable bilang default).
- `-z`: I-enable ang `zstd` transmission compression preset.
- `-v`, `--verbose`: I-output ang detalyadong statistics ng transmission.
- `-q`, `--quiet`: Pigilan ang non-error output.
- `-P`, `--progress`: I-output ang transmission progress telemetry.
- `-n`, `--dry-run`: I-simulate ang synchronization plan nang hindi nagsusulat o nagbubura ng mga file sa disk.
- `--stall-timeout <SECS>`: Itigil ang proseso kung walang incremental bytes na dumating o kung ang disk write ay lumampas sa tinukoy na bilang ng segundo (default `60`; `0` para i-disable).
- `--exclude <PATTERN>`: I-exclude ang mga path ayon sa wildcard pattern; maaaring ulitin.
- `--subdir <PATH>`: Limitahan ang saklaw ng synchronization sa isang relative subdirectory.
- `--no-gitignore`: Huwag basahin ang `.gitignore`.
- `--ignore-file <PATH>`: Tukuyin ang isang custom ignore rules file.
- `--delete`: I-sync ang mga operasyon ng pagbura sa kabilang panig.
- `--conflict <POLICY>`: Patakaran sa pagresolba ng conflict; maaaring `newest` (default) o `keep-both`.
- `--watch`: Patuloy na subaybayan ang mga pagbabago sa file system at magsagawa ng incremental synchronization.

### Transmission at koneksyon

- `-p`, `--ssh-port <PORT>`: Palitan ang port para sa SSH connection.
- `-i`, `--identity <KEY_PATH>`: Tukuyin ang SSH private key; maaaring ulitin.
- `--remote-bin <BIN>`: Path ng `msync` na patatakbuhin sa remote; default ay `msync`.
- `--strict-host-key <POLICY>`: Patakaran para sa SSH host key; maaaring `accept-new` (default), `strict`, o `insecure`.
- `--tcp-only`: Laktawan ang UDP traversal at, sa pamamagitan ng koordinasyon sa SSH, i-enable ang multi-TCP aggregation ng [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: Bilang ng concurrent UDP ports para sa aggregation, sa saklaw na `1..=8`; default ay `4`.
- `--tcp-conns <N>`: Bilang ng concurrent TCP connections sa TCP fallback o `--tcp-only` mode, sa saklaw na `1..=6`; default ay `3`, at magbabahagi ng iisang random na listening port.
- `--workers <N>`: Bilang ng computation threads; `0` para sa automatic allocation.
- `--no-pin`: I-disable ang CPU core affinity binding.
- `--cc <MODE>`：Mode ng congestion control, maaaring `highspeed`（default）、`smooth`、`balanced`。
- `--compress <LEVEL>`：Antas ng `zstd`, maaaring `auto`（default）、`off`、`ultrafast`、`superfast`、`fastest`、`fast`、`balanced`、`strong`、`high`。

### Pagpapatunay at output

- `--secret <TEXT>`：Shared key para sa direct connection mode。
- `--secret-ro`：Magpatunay gamit ang read-only na pahintulot。
- `--secret-file <PATH>`：Kunin ang shared key mula sa isang file。
- `--insecure-dev-secret`：Payagan ang built-in na development key, para lamang sa lokal na pagsubok。
- `--json`：I-output ang transmission telemetry sa format na JSON。
- `-V`, `--version`：Ipakita ang impormasyon ng bersyon。

### Mga subcommand

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：Mag-listen sa isang directory; ang `--once` ay katumbas ng `--max-sessions 1`。
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：I-push ang isang directory o isang single file。
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：I-pull patungo sa isang lokal na directory。
- `sync <LOCAL_DIR> <PEER>`：Bidirectional na synchronization。
- `probe`：I-output ang profile ng NAT at interface ng lokal na makina, maaaring gamitin kasama ng `--json`。

## Detalye ng pagsusuri sa performance

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Single-machine na Criterion microbenchmark（macOS arm64）：Isang pass ng 64 MiB mixed load gamit ang FastCDC + BLAKE3 ay humigit-kumulang 966 MiB/s; ang pag-insert ng 100,000 na flat index ay humigit-kumulang 21.1 ms（4.7 M na entry/s）。

${ ./bench/detail.md }
