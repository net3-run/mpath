# Sinkronisasi File Inkremental Multipath

`msync` adalah alat baris perintah untuk sinkronisasi inkremental yang ditujukan untuk latensi tinggi, kehilangan paket acak, dan distribusi direktori lintas jaringan. Alat ini juga dapat digunakan sebagai pustaka yang dapat disematkan.

Alat ini membangun saluran kontrol melalui [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) dan secara otomatis memulai penerima di sisi jauh, lalu melakukan transmisi secara konkuren melalui empat saluran via jaringan publik tumpukan ganda dan jaringan tumpang tindih. Jika penembusan gagal, alat ini beralih ke agregasi TCP multipath [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dan menggunakan DPLPMTUD untuk mendeteksi MTU jalur secara adaptif.

Untuk lapisan data, alat ini menggunakan fragmentasi konten FastCDC, perbandingan ringkasan rentang, pengiriman langsung inkremental zero RTT, dan aliran frame `Bytes` zero-copy, serta mentransmisikan data secara transparan dengan `zstd` secara adaptif sesuai kecepatan jaringan aktual. Indeks direktori berupa tabel terurut datar ditambah ringkasan awalan. Fragmentasi file besar, hash akar BLAKE3, dan ringkasan fragmentasi semuanya diselesaikan dalam satu kali pembacaan disk.

## Perbandingan Kinerja

${ ./bench/overview.md }

## Instalasi

Klien dan penerima di sisi jauh harus menginstal `msync` secara bersamaan. Jika tidak terinstal di sisi jauh, baris perintah akan mengembalikan kode keluar `127` beserta petunjuk instalasi:

```bash
cargo install msync
```

Saat hanya diintegrasikan sebagai pustaka sinkronisasi inkremental asinkron, fitur `cli` bawaan dapat dinonaktifkan di `Cargo.toml` (`default-features = false`).

## Penggunaan

Sintaks parameter posisi sama dengan alat sinkronisasi direktori umum lainnya. Setelah saluran kontrol pertama kali dibuat melalui SSH, penembusan dan transmisi konkuren akan diselesaikan secara otomatis:

```bash
# Mendorong direktori lokal ke sisi jauh
msync -avz ./src user@host:/srv/assets

# Pratinjau rencana inkremental dan mengecualikan log serta file sementara
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Menarik dari sisi jauh ke direktori lokal
msync -avz user@host:/srv/assets ./dst
```

Mode koneksi langsung membuat sisi jauh mendengarkan di beberapa port UDP. Klien hanya memerlukan satu alamat masuk, dan selama tahap jabat tangan, koneksi akan otomatis diperluas ke semua port:

```bash
# Mendengarkan di sisi jauh; :0 membuat sistem mengalokasikan port dan mempertahankannya secara tetap antar sesi
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Mendorong, menarik, atau sinkronisasi dua arah
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Mendeteksi jenis NAT lokal serta alamat kandidat tumpukan ganda/jaringan tumpang tindih
msync probe
msync probe --json
```

### Pustaka yang Dapat Disematkan

```rust
//! Demonstrasi penggunaan `StandaloneSecretAuth`, `bind_listener`, `serve_conn`, dan `run_pull` untuk sinkronisasi penarikan lokalisasi dalam runtime `hio` single-thread.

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

## Keamanan

Mode UDP/TCP koneksi langsung wajib menyediakan kunci bersama (`--secret` atau `--secret-file`). Jika tidak ada, program akan langsung melaporkan kesalahan dan keluar, tanpa beralih ke nilai bawaan. Untuk pengujian lokal saja, dapat digunakan `--insecure-dev-secret`. Jika panggilan pustaka tidak mengatur `SyncConfig::session_key`, akan muncul peringatan dan kunci pengembangan publik akan digunakan. Lingkungan produksi wajib meneruskan kunci secara eksplisit.

Data dienkripsi dengan AES-256-GCM terarah yang diturunkan dari kunci sesi, dengan verifikasi per paket dan perlindungan terhadap pengulangan. Frame kontrol yang diubah atau dipalsukan akan ditolak pada tahap dekripsi. Kunci disensitisasi dalam output `Debug` dan dihapus saat dilepaskan.

Resolusi jalur penyimpanan menggunakan deskriptor file direktori root sinkronisasi sebagai jangkar: Linux memprioritaskan `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, sedangkan sistem Unix lainnya memverifikasi secara bertahap dengan `O_NOFOLLOW` untuk mencegah pelarian tautan simbolis. Masih terdapat jendela konkurensi untuk penggantian antara verifikasi dan pembukaan jalur selanjutnya. Untuk menghilangkan TOCTOU sepenuhnya, operasi baca-tulis ke disk perlu diubah menjadi operasi relatif fd sepenuhnya; ini merupakan item perbaikan di masa mendatang.

## Cache Status

Folder `.msync/` di direktori root sinkronisasi menyimpan indeks fragmentasi dan baseline sinkronisasi untuk melewati file yang tidak berubah. File status dilengkapi dengan checksum 16 byte di akhir; setelah ditulis, file akan disinkronkan ke disk dan direktori induknya diperbarui. Cache yang terputus akibat mati listrik atau terpotong akan dibuang saat dimuat dan dibangun ulang seperti sinkronisasi pertama.

Hanya satu sesi penulisan yang diizinkan per direktori: `.msync/state.lock` direbut menggunakan `File::try_lock`, dan penulis kedua akan langsung melaporkan kesalahan. Mode simulasi tidak membuat direktori ini.

## Parameter

### Parameter Umum

- `-a`, `--archive`: Pengaturan sinkronisasi arsip, penanda mode kompatibilitas, dan mengaktifkan rekursi direktori.
- `-r`, `--recursive`: Memindai direktori secara rekursif (aktif secara default).
- `-z`: Mengaktifkan pengaturan kompresi transmisi `zstd`.
- `-v`, `--verbose`: Menampilkan detail statistik transmisi.
- `-q`, `--quiet`: Menekan output selain kesalahan.
- `-P`, `--progress`: Menampilkan telemetri progres transmisi.
- `-n`, `--dry-run`: Menyimulasikan rencana sinkronisasi tanpa menulis atau menghapus file di disk.
- `--stall-timeout <SECS>`: Menghentikan proses jika tidak ada byte inkremental yang tiba atau penulisan ke disk tertunda lebih dari jumlah detik yang ditentukan (default `60`, `0` menonaktifkan).
- `--exclude <PATTERN>`: Mengecualikan jalur berdasarkan pola wildcard; dapat ditentukan berulang kali.
- `--subdir <PATH>`: Membatasi cakupan sinkronisasi ke subdirektori relatif.
- `--no-gitignore`: Tidak membaca `.gitignore`.
- `--ignore-file <PATH>`: Menentukan file aturan pengabaian kustom.
- `--delete`: Menyinkronkan operasi penghapusan ke sisi lain.
- `--conflict <POLICY>`: Menentukan kebijakan penyelesaian konflik, pilihan: `newest` (default) atau `keep-both`.
- `--watch`: Terus memantau perubahan sistem file dan melakukan sinkronisasi inkremental.

### Transmisi dan Koneksi

- `-p`, `--ssh-port <PORT>`: Menimpa port koneksi SSH.
- `-i`, `--identity <KEY_PATH>`: Menentukan kunci privat SSH; dapat ditentukan berulang kali.
- `--remote-bin <BIN>`: Jalur `msync` yang dijalankan di sisi jauh, default `msync`.
- `--strict-host-key <POLICY>`: Kebijakan kunci host SSH, pilihan: `accept-new` (default), `strict`, atau `insecure`.
- `--tcp-only`: Melewatkan penembusan UDP dan mengaktifkan agregasi TCP multipath [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) melalui koordinasi SSH.
- `--ports <N>`: Jumlah port UDP konkuren untuk agregasi, rentang `1..=8`, default `4`.
- `--tcp-conns <N>`: Jumlah koneksi TCP konkuren saat fallback ke TCP atau saat menggunakan `--tcp-only`, rentang `1..=6`, default `3`, menggunakan satu port pendengar acak bersama.
- `--workers <N>`: Jumlah thread komputasi, `0` berarti alokasi otomatis.
- `--no-pin`: Menonaktifkan afinitas pengikatan ke inti CPU.
- `--cc <MODE>`: mode kontrol kemacetan, pilihan yang tersedia `highspeed` (default), `smooth`, `balanced`.
- `--compress <LEVEL>`: level `zstd`, pilihan yang tersedia `auto` (default), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autentikasi dan Output

- `--secret <TEXT>`: kunci bersama untuk mode koneksi langsung.
- `--secret-ro`: autentikasi dengan izin baca saja.
- `--secret-file <PATH>`: membaca kunci bersama dari file.
- `--insecure-dev-secret`: mengizinkan kunci pengembangan bawaan, hanya untuk pengujian lokal.
- `--json`: mengeluarkan telemetri transfer dalam format JSON.
- `-V`, `--version`: menampilkan informasi versi.

### Subperintah

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: memantau direktori; `--once` setara dengan `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: mendorong direktori atau satu file.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: menarik ke direktori lokal.
- `sync <LOCAL_DIR> <PEER>`: sinkronisasi dua arah.
- `probe`: menampilkan profil NAT dan antarmuka lokal, dapat digunakan bersama `--json`.

## Detail Evaluasi Kinerja

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Microbenchmark Criterion tunggal (macOS arm64): satu putaran beban campuran 64 MiB dengan FastCDC + BLAKE3 sekitar 966 MiB/s; penyisipan 100.000 entri indeks datar sekitar 21,1 ms (4,7 juta entri/s).

${ ./bench/detail.md }
