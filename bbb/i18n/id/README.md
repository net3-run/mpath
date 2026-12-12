# Terminal Multi-Path Jaringan Lemah Lintas Platform

`bbb` adalah terminal interaktif jaringan lemah lintas platform sekaligus alat eksekusi perintah satu baris. Alat ini menggunakan [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) untuk bootstrapping control plane SSH dan otomatis memulai sesi jarak jauh, melalui [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) yang secara bersamaan mencoba empat kanal UDP hole punching untuk publik IPv4 / IPv6, overlay, dan LAN serta agregasi TCP bersama, dengan [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) yang menyediakan sinkronisasi status, passthrough gaya kursor, dan prediksi tombol lokal.

Semua sesi berbagi pool port daemon latar belakang yang sama. Setelah perpindahan antar Wi-Fi dan seluler atau gangguan jaringan sementara, hole punching ulang dan pemulihan sesi asli dilakukan secara otomatis tanpa perlu keluar dari terminal jarak jauh atau memuat ulang `tmux`.

## Perbandingan Performa

${ ./bench/overview.md }

## Instalasi

Jalankan `bbb` di kedua ujung secara bersamaan. Bisa dibangun dari repo ini lalu didistribusikan sesuai konfigurasi `~/.config/action`, atau langsung dikompilasi secara lokal:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Penggunaan

Sintaks login interaktif dan perintah satu baris sama dengan `ssh`; saat bertemu TTY dan perintah jarak jauh, PTY dialokasikan atau dilewati secara otomatis sesuai konvensi SSH.

```bash
# Login interaktif ke terminal jarak jauh
bbb user@host

# Eksekusi perintah satu baris jarak jauh (tanpa alokasi PTY)
bbb user@host ls -la

# Paksakan alokasi PTY untuk masuk ke program interaktif jarak jauh
bbb -t user@host tmux attach

# Koneksi langsung ke port daemon dan UUID sesi yang diketahui tanpa melalui SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Restart daemon jarak jauh (dieksekusi setelah upgrade bbb di sisi jarak jauh)
bbb --restart user@host

# Hanya restart daemon lokal
bbb --restart

# Lihat proses bbb, koneksi, dan status hole punching lokal
bbb --status

# Sekaligus lihat status host jarak jauh (mengambil satu snapshot via SSH)
bbb --status user@host

# Output yang dapat dibaca mesin
bbb --status --json
```

Ketika protokol bootstrap klien dan `bbb` jarak jauh tidak konsisten, ketidakcocokan versi dilaporkan langsung pada fase bootstrap tanpa degradasi diam-diam. Setelah memutakhirkan biner di kedua ujung, gunakan `bbb --restart user@host` agar daemon jarak jauh beralih ke biner baru; restart akan menghentikan sesi yang sedang berjalan di daemon tersebut.

### Parameter Baris Perintah

- `-t`, `--tty`: Paksakan alokasi pseudo-terminal meskipun perintah jarak jauh telah ditentukan.
- `-T`, `--no-tty`: Nonaktifkan alokasi pseudo-terminal, tidak boleh digunakan bersamaan dengan `-t`.
- `-p`, `--port <PORT>`: Override port SSH jarak jauh.
- `-i`, `--identity <PATH>`: Tentukan jalur kunci privat SSH.
- `--ssh-host-key <POLICY>`: Kebijakan kunci host SSH, pilihan: `strict`, `accept-new` (default), `no`.
- `--remote-bin <BIN>`: Nama file biner `bbb` yang dijalankan di sisi jarak jauh melalui SSH, default `bbb`.
- `--predict <MODE>`: Prediksi echo lokal, pilihan: `always` (default), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Jumlah port UDP yang diikat secara bersamaan per famili alamat, rentang `1..=8`, default `4`.
- `--tcp-only`: Nonaktifkan UDP hole punching, gunakan langsung kanal TCP bersama.
- `--timeout <SEC>`: Jumlah detik untuk menarik PTY sesi jarak jauh setelah tidak ada heartbeat dan tidak ada paket data, default `86400`, `0` berarti tidak menarik.
- `--daemon-idle <SEC>`: Jumlah detik setelah jumlah sesi nol sebelum daemon keluar dan menghapus socket, default `60`, `0` berarti berjalan terus.
- `--sock <PATH>`: Override jalur socket Unix untuk daemon tingkat pengguna lokal.
- `--restart`: Restart daemon tingkat pengguna; dengan `[user@]host` akan me-restart host tersebut via SSH, tanpa argumen akan me-restart mesin lokal.
- `--direct <ADDR>`: Koneksi langsung ke endpoint UDP/TCP daemon yang sedang berjalan tanpa melalui SSH.
- `--uuid <HEX>`: Kunci sesi 32-bit heksadesimal yang digunakan bersama `--direct`.
- `--status`: Tampilkan status daemon dan sesi lokal; dengan `[user@]host` akan juga menampilkan status jarak jauh.
- `--json`: Keluarkan hasil `--status` atau `--ls` dalam format JSON.
- `--daemon`: Jalankan secara eksplisit dalam mode daemon latar belakang berbagi port.
- `--serve-session`: Jalankan bootstrap frame `MPCTL1` melalui stdin/stdout, delegasikan satu sesi ke daemon tingkat pengguna.
- `--ls`: Daftarkan sesi aktif di daemon tingkat pengguna lokal.
- `--attach <ID>`: Sambung ulang ke PTY sesi aktif lokal dan sinkronkan tampilan full-screen mulai dari frame 0; di TTY, `Ctrl-^ d` untuk memisahkan tanpa menutup sesi jarak jauh, `Ctrl-^ .` untuk memutus koneksi.
- `--kill <ID>`: Hentikan sesi aktif dengan ID sesi 32-bit heksadesimal yang ditentukan.

### Pengecekan Status

`bbb --status` membaca snapshot ber-versi yang ditulis setiap proses ke direktori runtime, default `<socket 目录>/bbb-stat/<pid>.stat`, disegarkan setiap detik, dan dibersihkan setelah proses keluar atau hilang kontak 30 detik. Oleh karena itu:

- tidak ada pesan IPC baru antara `--status` dan daemon, sehingga tidak ada kopling versi protokol;
- status tetap dapat dibaca meskipun daemon hanging atau sebelum jaringan pulih;
- ukuran snapshot memiliki batas atas tetap, tabel jalur maksimal 32 entri, tidak membesar secara linear seiring jumlah jalur.

Output terdiri dari tiga bagian: `daemon` menampilkan port yang didengarkan, jumlah sesi, dan strategi keluar saat idle; `client` menampilkan pihak lawan, durasi sesi, tahap, rtt/loss, total kirim-terima kumulatif, dan jumlah jalur; `paths` menampilkan per slot tipe lane, status, rtt, loss, window, in-flight, total kirim-terima kumulatif, serta alamat lokal/pihak lawan. Di terminal, diwarnai berdasarkan status; di non-terminal atau dengan `--json`, output berupa teks polos atau JSON.

### Pemulihan Jaringan Lemah

Pemulihan diaktifkan secara bawaan, tidak memerlukan konfigurasi. Jika klien diam selama 600 ms, koneksi dianggap terputus, pulihkan dengan urutan berikut:

1. Ulangi hole punching menggunakan alamat kandidat terakhir yang diketahui (UDP, anggaran 2,5 detik);
2. Secara bersamaan sambung langsung ke port TCP bersama pihak lawan, yang berhasil lebih dulu yang menang;
3. Jika keduanya gagal, bootstrap ulang via SSH: jalankan `--serve-session` di sisi jarak jauh, tukarkan profil hole punching terbaru kedua pihak, server melakukan hole punching ulang ke alamat baru klien, dan jalur baru di-hot-join ke sesi mpath yang sama (uuid tidak berubah, PTY jarak jauh dan status aliran tetap dipertahankan).

Dasar penentuan hilang kontak adalah pesan yang diterima klien. Agar sesi idle tidak terdeteksi salah, daemon mengirim paksa sinkronisasi status (PTY) atau heartbeat 2 byte (exec) setiap detik saat idle, dan langsung merespons setiap heartbeat klien; hanya ketika benar-benar sunyi dua arah yang pemulihan dipicu. Langkah ke-3 bergantung pada TCP keluar biasa lewat SSH untuk menegosiasi ulang alamat kandidat, sisi server membuat `CreateSession` dengan uuid yang sama bersifat idempoten—hanya mengulang hole punching, bukan membangun ulang sesi. Anggaran total satu kali pemulihan 60 detik, setelah gagal dilakukan retry dengan backoff 2/3/5/8/10 detik.

Ketika sesi di sisi server sudah tidak ada (misalnya `--timeout` jarak jauh sudah lewat atau daemon di-restart), bootstrap ulang akan membuat sesi baru, `conv_id` jalur lama tidak lagi cocok sehingga pemulihan gagal; pada saat itu gunakan `bbb --restart user@host` untuk membersihkan lalu sambung ulang.

Switch diagnostik (jangan diset untuk penggunaan normal): `BBB_ROAM_TEST_SEC=<detik>` memaksa satu kali pemulihan saat sesi mencapai detik ke-n tersebut; `BBB_ROAM_TEST_SSH_ONLY=1` melewati dua langkah pertama, hanya melakukan bootstrap ulang via SSH.

### Daemon dan Keamanan

- Setelah direktori socket dinormalkan, kepemilikan dan izin `0700` divalidasi, socket-nya sendiri berukuran `0600`.
- Sebelum paket pertama, klien dengan UID berbeda diblokir via `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Demon hanya mengambil alih socket lama yang persis cocok dengan `--sock` baris perintah dan jalur dirinya sendiri, serta pihak lawannya sudah keluar atau tidak merespons.
- Linux menggunakan `pidfd_open` + `pidfd_send_signal`, Unix lainnya memverifikasi ulang identitas di latar belakang, sehingga TOCTOU akibat reuse PID dihilangkan.
- Input PTY, stdin exec (Unix), dan antrean output daemon semuanya dibatasi backpressure 4 MiB untuk menghindari blokir atau melumpuhkan seluruh sistem.

## Rincian Evaluasi Performa

${ ./bench/detail.md }
