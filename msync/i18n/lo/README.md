# ການຊິງໂຄຣນໄຟລ໌ແບບເພີ່ມເຕີມຫຼາຍເສັ້ນທາງ

`msync` ແມ່ນທຸລະກຳຄອມມັນຄສິນສ້າງສະບັບສ່ວນປ່ຽນ ຕັ້ງອອກສຳລັບການ sync ທີ່ມີຄວາມໜ້າຂ້າງສູງ, ການສູນເສຍພາກສ່ວນແບບສຸ່ມ ແລະ ການຈະລາງໂຄງສ້າງໄອເດນທິກາຮີຜ່ານໂຄງສ້າງເຄືອຂ່າຍຫຼາຍໂຄງສ້າງ, ຍັງສາມາດໃຊ້ເປັນສະໜາມຄວາມຕັ້ງໃຈແບບແນ່ນອນໄດ້.

ໂດຍມີການສ້າງຊ່ອງທາງຄວບຄຸມຜ່ານ [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ແລະ ອັດຕະໂນມັດເລີ່ມຕຳແຖມໜີ້ຮັບຟິ້ງ, ສົ່ງຜ່ານຊ່ອງທາງ 4 ແບບໃນໂຄງສ້າງເຄືອຂ່າຍທາງລູກຮຸ່ນຄູ່ ແລະ ເຄືອຂາຍຫມາຍແບບພ້ອມກັນກະໂພງ; ເມື່ອການກະໂພງລົ້ມເຫຼວ ສຸດທ້າຍໄປ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ເອກະສານ TCP ຫຼາຍແບບ, ແລະ ໃຊ້ DPLPMTUD ກວດສອບ MTU ຂອງຖາວອນແບບປັບຕົວ.

ດ້ານຂໍ້ມູນໃຊ້ FastCDC ຕັດປະເພດ, ສົມທຽບສະຫຼາກຂອບເຂດ, ສົ່ງສ່ວນປ່ຽນແປງແບບ RTT 0 ໂດຍໂດດດຽວ ແລະ ຂະບວນ `Bytes` ໂດຍບໍ່ເສຍຄຳສຳຄອບ, ປັບຕົວຕາມຄວາມໄວຕົວຈິງຂອງ `zstd` ຜ່ານ. ໂຄງສ້າງໄອເດນທິກາຮີແມ່ນຕາຕະລາງລຽງແບບແປ້ນພ້ອມກັບສະຫຼາກໄວ້, ແຟ້ງໃຫຍ່ຕັດປະເພດ, ຮາສຮູບ BLAKE3 ແລະ ສະຫຼາກປະເພດທັງໝົດສຳເລັດໃນການອ່ານປາກທຳແບບດຽວກັນ.

## ປຽບທຽບທ້ອນແຮງ

${ ./bench/overview.md }

## ຕິດຕັ້ງ

ໂທລະສັບແຮງ ແລະ ໂທລະສັບຮັບຟິ້ງຕຳແຖມໜີ້ຕ້ອງຕິດຕັ້ງ `msync` ເປັນຂະໜາດ. ເມື່ອຕຳແຖມໜີ້ບໍ່ໄດ້ຕິດຕັ້ງ, ທຸລະກຳຄອມມັນຄສິນສົ່ງຄວາມໝາຍ `127` ແລະ ແນະນຳການຕິດຕັ້ງ:

```bash
cargo install msync
```

ເມື່ອໃຊ້ເປັນສະໜາມຄວາມຕັ້ງໃຈສ້າງສະບັບສ່ວນປ່ຽນແບບ async ເທົ່ານັ້ນ, ສາມາດປິດເອກະສານ `cli` ເດືອນຜ່ານໃນ `Cargo.toml` (`default-features = false`).

## ການໃຊ້

ສຳນຽບພາກສ່ວນສາທາລະນະພ້ອມກັບທຸລະກຳ sync ໂຄງສ້າງໄອເດນທິກາຮີທົ່ວໄປ. ຫຼັງຈາກສ້າງຊ່ອງທາງຄວບຄຸມຜ່ານ SSH ຕອນທຳອິດ, ອັດຕະໂນມັດສ້າງກະໂພງ ແລະ ສົ່ງແບບພ້ອມກັນ:

```bash
# ໂຊກໂຄງສ້າງໄອເດນທິກາຮີທ້ອງຖິ່ນໄປຕຳແຖມໜີ້
msync -avz ./src user@host:/srv/assets

# ເບິ່ງສະບັບສ່ວນປ່ຽນ ແລະ ຕັດຫຼຸດໄຟລ໌ log ແລະ ໄຟລ໌ເລືອດ
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# ຄາວໂຄງສ້າງໄອເດນທິກາຮີຈາກຕຳແຖມໜີ້ມາທ້ອງຖິ່ນ
msync -avz user@host:/srv/assets ./dst
```

ໂໝດລູກໂຕ້ໂຕ້ໃນຕຳແຖມໜີ້ຟັງ UDP ຫຼາຍ port, ໂທລະສັບແຮງຕ້ອງການຫ້ອຍສ່ວນດຽວ, ຂະບວນຕັ້ງຕົວຈະຂະຫຍາຍໄປ port ທັງໝົດອັດຕະໂນມັດ:

```bash
# ຕຳແຖມໜີ້ຟັງ; :0 ແມ່ນລະບົບຈັດອັດຕາ port ແລະ ປັບຕາມຂະໜາດ
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# ໂຊກ, ຄາວ ຫຼື sync ກັບກັນ
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# ກວດສອບປະເພດ NAT ທ້ອງຖິ່ນ ແລະ ທ້ອງຖິ່ນຮຸ່ນຄູ່/ຫມາຍ
msync probe
msync probe --json
```

### ສະໜາມຄວາມຕັ້ງໃຈແບບແນ່ນອນ

```rust
//! ເປັນການສະແດງໃນ runtime `hio` ໂດຍມີ 1 ລາຍການ, ໃຊ້ `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ແລະ `run_pull` ເພື່ອສ້າງ sync ຄືນໂປຣເກວ.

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

## ຄວາມປອດໄພ

ໂໝດ UDP/TCP ລູກໂຕ້ໂຕ້ຕ້ອງມີຄຳສັ່ງຄຳລັບພ້ອມກັນ (`--secret` ຫຼື `--secret-file`), ຖ້າບໍ່ມີຈະສົ່ງຄວາມຂຶ້ນແນະນຳ ແລະ ບໍ່ກັບຄືນໄປຄ່າຢູ່ຕົ້ນ. ພຽງແຕ່ທົດສອບທ້ອງຖິ່ນແລ້ວໃຊ້ `--insecure-dev-secret` ໄດ້. ເມື່ອສະໜາມຄວາມຕັ້ງໃຈບໍ່ໄດ້ຕັ້ງ `SyncConfig::session_key` ຈະແຈ້ງ ແລະ ໃຊ້ຄຳສັ່ງຄຳລັບ dev ສາທາລະນະ, ຕ້ອງຕັ້ງໃນສະຖານທີ່ສຸດທ້າຍ.

ດ້ານຂໍ້ມູນປັບຕາມຄຳສັ່ງຄຳລັບຂະໜາດ ສ້າງ AES-256-GCM ສ່ວນບາງ, ກວດສອບແຕ່ລະພາກສ່ວນ ແລະ ປ້ອງກັນການປ້ຽນ, ພາກສ່ວນຄວບຄຸມທີ່ຖືກປັບ ຫຼື ສ້າງຂຶ້ນແບບຜິດ ຈະຖືກປະຕິເສດໃນຂະບວນປັບ. ຄຳສັ່ງຄຳລັບຖືກປັບໃນ `Debug` ອອກ, ແລະ ຖືກລ້າງເມື່ອປ່ອຍ.

ການແຍກປາກທຳແນ່ນອນໃຊ້ fd ຂອງໂຄງສ້າງໄອເດນທິກາຮີ sync ປານ: Linux ຕັ້ງ `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ຖາວອນ, Unix ອື່ນກວດ `O_NOFOLLOW` ແຕ່ລະຂັ້ນ, ປ້ອງກັນ symlink ຜ່ານ. ກວດແລ້ວກັບການເປີດປາກທຳຍັງມີໂອກາດແທນໄວ້, ຕ້ອງປ່ຽນຂຶ້ນ/ລົງປາກທຳເປັນ fd ທຸກຂັ້ນ ເພື່ອລ້າງ TOCTOU ອ້າງ, ນີ້ແມ່ນໂຄງສ້າງຕໍ່ໄປ.

## ຂໍ້ມູນ cache ສະຖານະ

ໃນໂຄງສ້າງໄອເດນທິກາຮີ sync ມີ `.msync/` ບັນທຶກ index ສ່ວນ ແລະ ຕຳແຜ່ນ sync, ໃຊ້ເພື່ອຕາບອນໄຟລ໌ທີ່ບໍ່ໄດ້ປ່ຽນ. ໄຟລ໌ສະຖານະມີຫຼັງ verify 16 ຫຼັກ, ຕັດສ່ວນແລ້ວສົ່ງປາກທຳ ແລະ ເຮັດໄປໃນໂຄງສ້າງໄອເດນທິກາຮີພໍ; cache ທີ່ຫຼຸດ ຫຼື ຕັດ ຈະຖືກປັດຫຼັງໃນການອ່ານ, ສ້າງໃໝ່ແບບ sync ຕອນທຳອິດ.

ໂຄງສ້າງໄອເດນທິກາຮີດຽວປ່ອຍໃຫ້ແຕ່ຂະໜາດດຽວ: `.msync/state.lock` ຖືກ `File::try_lock` ຊ່ອງ, ຂະໜາດທີ 2 ຈະສົ່ງຄວາມຂຶ້ນແນະນຳ. ໂໝດທົດສອບບໍ່ສ້າງໂຄງສ້າງໄອເດນທິກາຮີນີ້.

## ຄຳສັ່ງ

### ຄຳສັ່ງທົ່ວໄປ

- `-a`, `--archive`: ສະບັບສ່ວນປ່ຽນແບບ archive, ລາຍການປັບຕົວ, ເປີດ recursive ໂຄງສ້າງໄອເດນທິກາຮີ.
- `-r`, `--recursive`: ກວດໂຄງສ້າງໄອເດນທິກາຮີແບບ recursive (ເປີດຢູ່).
- `-z`: ເປີດ compression `zstd` ເພື່ອສົ່ງ.
- `-v`, `--verbose`: ອອກລາຍລະອຽດສະຖິຕິການສົ່ງ.
- `-q`, `--quiet`: ຍື່ນຫຼຸດລາຍລະອຽດທີ່ບໍ່ແມ່ນ error.
- `-P`, `--progress`: ອອກລາຍລະອຽດຄວາມຄືບໜ້າການສົ່ງ.
- `-n`, `--dry-run`: ທົດສອບແຜນ sync, ບໍ່ຕັດ ຫຼື ລຳລາງໄຟລ໌ໃນປາກ.
- `--stall-timeout <SECS>`: ຖ້າບໍ່ມີຂໍ້ມູນປ່ຽນຮອດ ຫຼື ຕັດປາກ ຫຼາຍກວ່າຈຳນວນວິນາທີ ຈະຢຸດ (ເດືອນ `60`, `0` ປິດ).
- `--exclude <PATTERN>`: ຕັດຫຼຸດໂຖວ່ງຕາມ pattern, ສາມາດລາຍການຄືນ.
- `--subdir <PATH>`: ປິດຂອບເຂດ sync ໃນໂຄງສ້າງໄອເດນທິກາຮີຍ່ອຍ.
- `--no-gitignore`: ບໍ່ອ່ານ `.gitignore`.
- `--ignore-file <PATH>`: ຊີ້ໄຟລ໌ຄວາມຕັດຫຼຸດຕົນເອງ.
- `--delete`: ສົ່ງການລຳລາງໄປຕັ້ງ.
- `--conflict <POLICY>`: ແກ້ໄຂ conflict, ສາມາດເລືອກ `newest` (ເດືອນ) ຫຼື `keep-both`.
- `--watch`: ຟັງການປ່ຽນຂອງລະບົບໄຟລ໌ ແລະ sync ສ່ວນປ່ຽນ.

### ການສົ່ງ ແລະ ການເຊື່ອມຕໍ່

- `-p`, `--ssh-port <PORT>`: ປັບ SSH port.
- `-i`, `--identity <KEY_PATH>`: ຊີ້ private key SSH, ສາມາດລາຍການຄືນ.
- `--remote-bin <BIN>`: ໂຖວ່ງ `msync` ໃນຕຳແຖມໜີ້, ເດືອນ `msync`.
- `--strict-host-key <POLICY>`: ຄວາມຕັ້ງ SSH host key, ສາມາດເລືອກ `accept-new` (ເດືອນ), `strict`, `insecure`.
- `--tcp-only`: ຕາບອນ UDP ກະໂພງ, ໃຊ້ SSH ຮ່ວມ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ເອກະສານ TCP ຫຼາຍແບບ.
- `--ports <N>`: ຈຳນວນ UDP ports ແບບພ້ອມ, ຂອບ `1..=8`, ເດືອນ `4`.
- `--tcp-conns <N>`: ຈຳນວນ TCP connections ແບບພ້ອມໃນ TCP ສຸດທ້າຍ ຫຼື `--tcp-only`, ຂອບ `1..=6`, ເດືອນ `3`, ແບ່ງປັນ port ຟັງແບບ random ດຽວ.
- `--workers <N>`: ຈຳນວນ thread ຄິດ, `0` ແມ່ນຈັດອັດຕາ.
- `--no-pin`: ປິດ CPU affinity.
- `--cc <MODE>`: ໂໝດຄວບຄຸມຄວາມແອອັດ, ເລືອກໄດ້ `highspeed` (ຄ່າເລີ່ມຕົ້ນ), `smooth`, `balanced`.
- `--compress <LEVEL>`: ລະດັບ `zstd`, ເລືອກໄດ້ `auto` (ຄ່າເລີ່ມຕົ້ນ), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### ການຢືນຢັນຕົວຕົນ ແລະ ຜົນລັບ

- `--secret <TEXT>`: ຄີລັບທີ່ໃຊ້ຮ່ວມກັນສຳລັບໂໝດເຊື່ອມຕໍ່ໂດຍກົງ.
- `--secret-ro`: ຢືນຢັນຕົວຕົນດ້ວຍສິດອ່ານຢ່າງດຽວ.
- `--secret-file <PATH>`: ອ່ານຄີລັບທີ່ໃຊ້ຮ່ວມກັນຈາກໄຟລ໌.
- `--insecure-dev-secret`: ອະນຸຍາດໃຫ້ໃຊ້ຄີພັດທະນາທີ່ມີຢູ່ໃນໂປແກຣມ, ສຳລັບການທົດສອບໃນເຄື່ອງຕົນເອງເທົ່ານັ້ນ.
- `--json`: ສົ່ງຂໍ້ມູນວັດແທກການຖ່າຍໂອນໃນຮູບແບບ JSON.
- `-V`, `--version`: ສະແດງຂໍ້ມູນເວີຊັນ.

### ຄຳສັ່ງຍ່ອຍ

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: ຕິດຕາມໄດເຣັກທໍຣີ; `--once` ເທົ່າກັບ `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: ສົ່ງໄດເຣັກທໍຣີ ຫຼື ໄຟລ໌ດຽວ.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: ດຶງມາຍັງໄດເຣັກທໍຣີໃນເຄື່ອງທ້ອງຖິ່ນ.
- `sync <LOCAL_DIR> <PEER>`: ຊິງຄ໌ຂໍ້ມູນສອງທິດທາງ.
- `probe`: ສະແດງຂໍ້ມູນລັກສະນະ NAT ແລະ ອິນເຕີເຟສຂອງເຄື່ອງນີ້, ສາມາດໃຊ້ຮ່ວມກັບ `--json` ໄດ້.

## ລາຍລະອຽດການວັດແທກປະສິດທິພາບ

${ ./bench/pairwise.md }

${ ./bench/local.md }

> ມິກໂຣເບນຊ໌ມາກ Criterion ໃນເຄື່ອງດຽວ (macOS arm64): ການໂຫຼດງານແບບປະສົມ 64 MiB ຮອບດຽວດ້ວຍ FastCDC + BLAKE3 ໄດ້ປະມານ 966 MiB/s; ການເພີ່ມລາຍການດັດຊະນີແບບຮາບພຽງ 100,000 ລາຍການ ໃຊ້ເວລາປະມານ 21.1 ms (4.7 M ລາຍການ/ວິນາທີ).

${ ./bench/detail.md }
