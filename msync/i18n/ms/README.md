# Penyelarasan fail inkremental berbilang laluan

`msync` ialah alat baris perintah penyelarasan inkremental yang direka untuk kependaman tinggi, kehilangan paket rawak dan pengedaran direktori merentasi rangkaian; ia juga boleh digunakan sebagai pustaka terbenam.

Ia menubuhkan saluran kawalan melalui [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) dan secara automatik melancarkan penerima di lokasi jauh, kemudian melakukan penghantaran tembusan serentak melalui empat saluran—rangkaian awam dwi-tindan dan rangkaian tindanan; jika tembusan gagal, ia beralih kepada agregasi TCP berbilang laluan [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dan menggunakan DPLPMTUD untuk mengesan MTU laluan secara adaptif.

Rajah data menggunakan pembahagian kandungan FastCDC, perbandingan ringkasan julat, tolakan langsung inkremental sifar RTT dan aliran bingkai `Bytes` salinan sifar, serta penghantaran `zstd` telus mengikut kelajuan talian sebenar secara adaptif. Indeks direktori terdiri daripada jadual tersusun rata ditambah ringkasan awalan; pembahagian fail besar, hash akar BLAKE3 dan ringkasan blok semuanya diselesaikan dalam satu larian bacaan cakera.

## Perbandingan prestasi

${ ./bench/overview.md }

## Pemasangan

Pelanggan dan penerima jauh perlu memasang `msync` pada masa yang sama. Jika ia tidak dipasang di lokasi jauh, baris perintah akan mengembalikan kod keluar `127` dan paparan arahan pemasangan:

```bash
cargo install msync
```

Apabila hanya disepadukan sebagai pustaka penyelarasan inkremental asinkron, ciri `cli` lalai boleh dinyahaktifkan dalam `Cargo.toml` (`default-features = false`).

## Penggunaan

Sintaks parameter kedudukan adalah sepadan dengan alat penyelarasan direktori yang lazim. Selepas saluran kawalan pertama kali ditubuhkan melalui SSH, tembusan dan penghantaran serentak akan diselesaikan secara automatik:

```bash
# Tolak direktori tempatan ke lokasi jauh
msync -avz ./src user@host:/srv/assets

# Pratonton rancangan inkremental dan kecualikan log serta fail sementara
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Tarik dari lokasi jauh ke direktori tempatan
msync -avz user@host:/srv/assets ./dst
```

Mod sambungan terus mendengar pada pelbagai port UDP di lokasi jauh; pelanggan hanya memerlukan satu alamat masuk, dan fasa jabat tangan akan mengembangkannya secara automatik ke semua port:

```bash
# Dengar di lokasi jauh; :0 membiarkan sistem memperuntukkan port dan mengekalkannya secara tetap antara sesi
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Tolak, tarik atau selaraskan dua hala
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Kesan jenis NAT tempatan serta alamat calon dwi-tindan/rangkaian tindanan
msync probe
msync probe --json
```

### Pustaka terbenam

```rust
//! Demonstrasi penggunaan `StandaloneSecretAuth`, `bind_listener`, `serve_conn` dan `run_pull` dalam masa jalan `hio` satu bebenang untuk melakukan penyelarasan tarik gelung tempatan.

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

## Keselamatan

Mod UDP/TCP sambungan terus mesti menyediakan kunci kongsi (`--secret` atau `--secret-file`); jika tiada, ralat akan dilaporkan terus dan program akan keluar tanpa beralih kepada nilai lalai terbina dalam. Hanya untuk ujian tempatan, `--insecure-dev-secret` boleh digunakan. Jika panggilan pustaka tidak menetapkan `SyncConfig::session_key`, amaran akan dikeluarkan dan kunci pembangunan awam akan digunakan; persekitaran pengeluaran mesti menghantarnya secara eksplisit.

Rajah data disulitkan menggunakan AES-256-GCM berarah yang diterbitkan daripada kunci sesi, dengan pengesahan setiap paket dan perlindungan terhadap main semula; bingkai kawalan yang diubah atau dipalsukan akan ditolak semasa fasa penyulitan. Kunci disamarkan dalam output `Debug` dan dihapuskan semasa pelepasan.

Penerjemahan laluan penulisan ke cakera menggunakan deskriptor fail direktori akar penyelarasan sebagai sauh: Linux mengutamakan `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, manakala sistem Unix lain mengesahkan secara berperingkat dengan `O_NOFOLLOW` untuk menghalang pelarian pautan simbolik. Masih terdapat tetingkap penggantian serentak antara pengesahan dan pembukaan fail mengikut laluan kemudian; untuk menghapuskan TOCTOU sepenuhnya, bacaan dan penulisan ke cakera perlu diubah kepada operasi relatif fd sepenuhnya—ini merupakan item pengubahsuaian akan datang.

## Cache status

Folder `.msync/` di bawah direktori akar penyelarasan menyimpan indeks blok dan garis dasar penyelarasan untuk melangkau fail yang tidak berubah. Fail status mempunyai ekor pengesahan 16 bait; selepas ditulis, ia diselaraskan ke cakera dan direktori induknya dikemas kini. Cache yang terputus akibat kegagalan kuasa atau pemotongan akan dibuang semasa pemuatan dan dibina semula mengikut penyelarasan pertama.

Hanya satu sesi penulisan dibenarkan pada direktori yang sama pada satu masa: `.msync/state.lock` direbut menggunakan `File::try_lock`, dan penulis kedua akan terus melaporkan ralat. Mod latihan tidak mencipta folder ini.

## Parameter

### Parameter umum

- `-a`, `--archive`: pratetap penyelarasan arkib, penanda mod serasi, dan mengaktifkan rekursi direktori.
- `-r`, `--recursive`: imbas direktori secara rekursif (diaktifkan secara lalai).
- `-z`: aktifkan pratetap mampatan penghantaran `zstd`.
- `-v`, `--verbose`: paparkan butiran statistik penghantaran.
- `-q`, `--quiet`: sembunyikan output selain ralat.
- `-P`, `--progress`: paparkan telemetri kemajuan penghantaran.
- `-n`, `--dry-run`: uji rancangan penyelarasan tanpa menulis atau memadam fail pada cakera.
- `--stall-timeout <SECS>`: hentikan operasi jika tiada bait inkremental diterima atau penulisan ke cakera melebihi bilangan saat yang ditetapkan (lalai `60`, `0` untuk menyahaktifkan).
- `--exclude <PATTERN>`: kecualikan laluan mengikut corak wildcard; boleh dinyatakan berulang kali.
- `--subdir <PATH>`: hadkan skop penyelarasan kepada subdirektori relatif.
- `--no-gitignore`: jangan baca `.gitignore`.
- `--ignore-file <PATH>`: tentukan fail peraturan pengabaian tersuai.
- `--delete`: selaraskan operasi pemadaman ke pihak lawan.
- `--conflict <POLICY>`: dasar penyelesaian konflik, pilihan termasuk `newest` (lalai) atau `keep-both`.
- `--watch`: terus memantau perubahan sistem fail dan melakukan penyelarasan inkremental.

### Penghantaran dan sambungan

- `-p`, `--ssh-port <PORT>`: tindih port sambungan SSH.
- `-i`, `--identity <KEY_PATH>`: tentukan kunci peribadi SSH; boleh dinyatakan berulang kali.
- `--remote-bin <BIN>`: laluan `msync` yang dijalankan di lokasi jauh, lalai `msync`.
- `--strict-host-key <POLICY>`: dasar kunci hos SSH, pilihan termasuk `accept-new` (lalai), `strict` atau `insecure`.
- `--tcp-only`: langkau tembusan UDP dan aktifkan agregasi TCP berbilang laluan [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) melalui penyelarasan SSH.
- `--ports <N>`: bilangan port UDP serentak untuk agregasi, julat `1..=8`, lalai `4`.
- `--tcp-conns <N>`: bilangan sambungan TCP serentak semasa beralih kembali kepada TCP atau dalam mod `--tcp-only`, julat `1..=6`, lalai `3`, berkongsi satu port pendengaran rawak.
- `--workers <N>`: bilangan bebenang pengiraan, `0` untuk peruntukan automatik.
- `--no-pin`: nyahaktifkan keakraban penempelan pada teras CPU.
- `--cc <MODE>`：mod kawalan kesesakan, pilihan: `highspeed` (lalai), `smooth`, `balanced`.
- `--compress <LEVEL>`：tahap `zstd`, pilihan: `auto` (lalai), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Pengesahan dan Output

- `--secret <TEXT>`：kunci perkongsian untuk mod sambungan terus.
- `--secret-ro`：pengesahan dengan kebenaran baca sahaja.
- `--secret-file <PATH>`：baca kunci perkongsian daripada fail.
- `--insecure-dev-secret`：benarkan kunci pembangunan terbina dalam, hanya untuk ujian tempatan.
- `--json`：output telemetri penghantaran dalam format JSON.
- `-V`, `--version`：papar maklumat versi.

### Subperintah

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：dengar direktori; `--once` setara dengan `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：tolak direktori atau fail tunggal.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：tarik ke direktori tempatan.
- `sync <LOCAL_DIR> <PEER>`：penyegerakan dua hala.
- `probe`：papar profil NAT dan antara muka mesin tempatan, boleh digabungkan dengan `--json`.

## Butiran Penilaian Prestasi

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Penanda aras mikro Criterion single-mesin (macOS arm64): beban campuran 64 MiB satu laluan FastCDC + BLAKE3 mencapai kira-kira 966 MiB/s; 100,000 kemasukan indeks rata mengambil masa kira-kira 21.1 ms (4.7 M entri/s).

${ ./bench/detail.md }
