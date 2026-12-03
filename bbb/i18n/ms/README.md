# Terminal Rangkaian Lemah Pelbagai Laluan Lintang Platform

`bbb` ialah terminal interaktif rangkaian lemah lintang platform dan alat laksanakan arahan satu baris. Ia menggunakan [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) untuk melancarkan permulaan satah kawalan SSH dan secara automatik melancarkan sesyen jarak jauh, melalui [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) mencuba secara serentak empat saluran penembusan UDP (IPv4 / IPv6 awam, rangkaian overlay dan LAN) serta agregasi TCP bersama, manakala [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) menyediakan penyegerakan keadaan, laluan telus gaya kursor dan ramalan kekunci tempatan.

Semua sesyen berkongsi kolam port proses pengawal latar belakang yang sama. Selepas beralih antara Wi-Fi dan rangkaian selular atau gangguan rangkaian sementara, sistem secara automatik menembusi semula dan memulihkan sesyen asal, tanpa perlu keluar dari terminal jarak jauh atau memuat semula `tmux`.

## Perbandingan Prestasi

${ ./bench/overview.md }

## Pemasangan

Kedua-dua hujung melaksanakan `bbb` serentak. Selepas pembinaan di repositori ini, boleh mengagihkan mengikut konfigurasi `~/.config/action`, atau terus mengkompilasi setempat:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Penggunaan

Sintaks log masuk interaktif dan arahan satu baris adalah sama dengan `ssh`; apabila bertemu TTY dan arahan jarak jauh, PTY diagihkan atau dilangkau secara automatik mengikut konvensyen SSH.

```bash
# Log masuk terminal jarak jauh secara interaktif
bbb user@host

# Melaksanakan arahan satu baris jarak jauh (tanpa mengagihkan PTY)
bbb user@host ls -la

# Paksa agihan PTY untuk masuk ke program interaktif jarak jauh
bbb -t user@host tmux attach

# Sambungan terus ke port pengawal dan UUID sesyen yang diketahui tanpa melalui SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Memulakan semula proses pengawal jarak jauh (jalankan selepas menaikkan taraf bbb jarak jauh)
bbb --restart user@host

# Memulakan semula proses pengawal tempatan sahaja
bbb --restart

# Menunjukkan proses bbb, sambungan dan keadaan penembusan tempatan
bbb --status

# Menunjukkan keadaan hos jarak jauh serentak (mengambil satu snapshot melalui SSH)
bbb --status user@host

# Output boleh dibaca mesin
bbb --status --json
```

Apabila protokol permulaan antara klien dan `bbb` jarak jauh tidak sepadan, sistem akan melaporkan pertembungan versi secara langsung pada fasa permulaan, tidak akan menurunkan taraf secara senyap. Selepas menaikkan taraf binari kedua-dua hujung, gunakan `bbb --restart user@host` untuk membolehkan proses pengawal jarak jauh menggantikan binari baharu; permulaan semula akan menamatkan sesyen yang sedang berjalan pada proses pengawal tersebut.

### Parameter Baris Perintah

- `-t`, `--tty`: Walaupun arahan jarak jauh telah ditentukan, tetap paksa agihan pseudo-terminal.
- `-T`, `--no-tty`: Lumpuhkan agihan pseudo-terminal, tidak boleh digunakan bersama `-t`.
- `-p`, `--port <PORT>`: Timpa port SSH jarak jauh.
- `-i`, `--identity <PATH>`: Tetapkan laluan kunci peribadi SSH.
- `--ssh-host-key <POLICY>`: Dasar kunci hos SSH, pilihan `strict`, `accept-new` (lalai), `no`.
- `--remote-bin <BIN>`: Nama fail boleh laksanakan `bbb` yang dilarikan di jarak jauh melalui SSH, lalai `bbb`.
- `--predict <MODE>`: Ramalan gema tempatan, pilihan `always` (lalai), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Bilangan port UDP terikat serentak bagi setiap keluarga alamat, julat `1..=8`, lalai `4`.
- `--tcp-only`: Lumpuhkan penembusan UDP, gunakan terus saluran TCP bersama.
- `--timeout <SEC>`: Bilangan saat untuk mengambil semula PTY sesyen jarak jauh selepas tiada denyut dan tiada pakej data, lalai `86400`, `0` tidak diambil semula.
- `--daemon-idle <SEC>`: Bilangan saat untuk proses pengawal keluar dan membuang soket selepas bilangan sesyen menjadi sifar, lalai `60`, `0` kekal berjalan.
- `--sock <PATH>`: Timpa laluan soket Unix bagi proses pengawal peringkat pengguna tempatan.
- `--restart`: Memulakan semula proses pengawal peringkat pengguna; dengan `[user@]host`, memulakan semula hos tersebut melalui SSH; tanpa, memulakan semula mesin tempatan.
- `--direct <ADDR>`: Sambungan terus ke titik akhir UDP/TCP proses pengawal yang sedang berjalan tanpa melalui SSH.
- `--uuid <HEX>`: Kunci sesyen 32 bit heksadesimal yang digunakan bersama `--direct`.
- `--status`: Keluaran keadaan proses pengawal dan sesyen tempatan; dengan `[user@]host`, turut keluaran keadaan jarak jauh.
- `--json`: Keluaran hasil `--status` atau `--ls` dalam format JSON.
- `--daemon`: Secara eksplisit mula dalam mod proses pengawal port bersama latar belakang.
- `--serve-session`: Laksanakan pembingkitan bingkai `MPCTL1` melalui input/output standard, menyerahkan sesyen tunggal kepada proses pengawal peringkat pengguna.
- `--ls`: Senaraikan sesyen yang masih hidup dalam proses pengawal peringkat pengguna tempatan.
- `--attach <ID>`: Sambung semula ke PTY sesyen yang masih hidup tempatan, dan penyegerakan skrin penuh dari bingkai 0; dalam TTY, `Ctrl-^ d` untuk mengekalkan sesyen jarak jauh dan berpisah, `Ctrl-^ .` untuk memutuskan.
- `--kill <ID>`: Tamatkan sesyen yang masih hidup dengan ID sesyen 32 bit heksadesimal yang ditentukan.

### Peninjauan Keadaan

`bbb --status` membaca snapshot berversi yang ditulis oleh setiap proses ke direktori pelaksanaan, lalai `<socket 目录>/bbb-stat/<pid>.stat`, segar setiap saat, dibersihkan selepas proses keluar atau hilang kaitan 30 saat. Oleh itu:

- Tiada mesej IPC baharu antara `--status` dan proses pengawal, maka tiada pengikatan versi protokol;
- Keadaan masih boleh dibaca sebelum proses pengawal mati palsu atau pemulihan rangkaian;
- Saiz snapshot mempunyai had tetap, jadual laluan maksimum 32 item, tidak mengembang secara linear mengikut bilangan laluan.

Output dibahagikan kepada tiga bahagian: `daemon` menyenaraikan port pendengaran, bilangan sesyen dan dasar keluar bila rehat; `client` menyenaraikan pihak lawan, tempoh sesyen, fasa, rtt/khilaf pakej, jumlah hantar-terima terkumpul dan bilangan laluan; `paths` mengikut slot menyenaraikan jenis lorong, keadaan, rtt, khilaf pakej, tetingkap, dalam penerbangan, jumlah hantar-terima terkumpul dan alamat pihak ini/pihak lawan. Dalam terminal, warna mengikut keadaan; bukan terminal atau `--json`, keluaran teks bersih atau JSON.

### Pemulihan Rangkaian Lemah

Pemulihan dibuka secara lalai, tiada konfigurasi diperlukan. Klien senyap 600 ms dianggap hilang kaitan, pemulihan mengikut urutan berikut:

1. Gunakan alamat calon yang diketahui terakhir untuk menembusi semula (UDP, belanjawan 2.5 saat);
2. Secara serentak sambung terus ke port TCP bersama pihak lawan, yang berjaya dahulu menang;
3. Apabila kedua-duanya gagal, bingkit semula melalui SSH: laksanakan `--serve-session` jarak jauh, tukar fail penembusan terbaharu kedua-dua pihak, server menembusi semula ke alamat baharu klien, dan tambah pautan baharu secara panas ke dalam sesyen mpath yang sama (uuid tidak berubah, PTY jarak jauh dan keadaan aliran dikekalkan).

Asas penentuan hilang kaitan ialah pakej yang diterima oleh klien. Untuk mengelakkan sesyen rehat disilap tentukan, proses pengawal memaksa hantar penyegerakan keadaan (PTY) atau denyut 2 bait (exec) setiap saat ketika rehat, dan segera menjawab setiap denyut klien; hanya bila benar-benar senyap dua hala barulah masuk ke pemulihan. Langkah ke-3 bergantung pada TCP keluar biasa SSH untuk runding semula alamat calon, `CreateSession` untuk uuid yang sama bersifat idempoten di server, hanya tembusi semula, tidak bina semula sesyen. Belanjawan jumlah pemulihan tunggal 60 saat, setelah gagal, cuba semula dengan undak 2/3/5/8/10 saat.

Apabila sesyen server tidak wujud lagi (contohnya `--timeout` jarak jauh tamat atau proses pengawal dimulakan semula), bingkit semula akan cipta sesyen baharu, `conv_id` pautan lama tidak lagi sepadan, pemulihan gagal; pada masa ini gunakan `bbb --restart user@host` untuk membersihkan dan sambung semula.

Suap diagnostik (jangan tetapkan semasa penggunaan normal): `BBB_ROAM_TEST_SEC=<saat>` memaksa laksanakan satu pemulihan apabila sesyen mencapai saat tersebut; `BBB_ROAM_TEST_SSH_ONLY=1` langkau dua langkah pertama, hanya melalui SSH bingkit semula.

### Proses Pengawal dan Keselamatan

- Selepas penormalan direktori soket, sahkan pemilik dan keizinan `0700`, soket itu sendiri ialah `0600`.
- Sebelum pakej pertama, halang klien UID berbeza mengikut `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Proses pengawal hanya mengambil alih soket usang yang padanan tepat laluan `--sock` baris perintah dengan laluan sendiri, dan pihak lawan telah keluar atau tidak memberi respon.
- Linux menggunakan `pidfd_open` + `pidfd_send_signal`, Unix lain semak semula identiti di latar belakang, menghilangkan TOCTOU yang timbul daripada guna semula PID.
- Input PTY, stdin exec (Unix) dan barisan gilir output proses pengawal semuanya ditetapkan had tekanan balik 4 MiB, elak sesak atau membebankan seluruh mesin.

## Butiran Penilaian Prestasi

${ ./bench/detail.md }
