# Arsitektur Transmisi Multi-Peta Multi-Pembawa

`mpath` adalah tumpukan protokol transmisi multi-peta independen untuk node lintas platform dengan latensi tinggi, rasio kehilangan paket tinggi, dan daya komputasi terbatas, yang mengadopsi penggerak asinkron terpadu berbasis selesai/ready dari `hio` beserta pool buffer zero-copy, serta memisahkan pembentukan koneksi lapis kontrol, punching tembus NAT, pengiriman-penerimaan multi-pembawa, dan pengendalian keramaian per aliran menjadi keluarga crate yang dapat dicabut-pasang.

## Batas Modul dan Topologi Dependensi

```mermaid
flowchart TD
  App["Aplikasi atas atau jaringan virtual"] --> Boot["mpath-boot (punching 4 kanal dual-stack, STUN, pembukaan dan pengulangan TCP simultan)"]
  Msync["msync (mesin sinkronisasi inkremental multi-peta dan baris perintah)"] --> Boot
  Bbb["bbb (terminal jaringan lemah multi-peta lintas platform, prediksi lokal, dan rekonekasi tanpa disadari)"] --> Boot
  Bbb --> BbbTerm["bbb-term (parsing VT state machine murni, sinkronisasi perbedaan, dan prediksi lokal)"]
  Boot --> Hio["mpath-hio (runtime zero-copy hio, pembawa UDP/TCP dan lapisan perakitan)"]
  Boot --> Obfs["mpath-obfs (pengaburan aliran berbasis ihash dan demultiplexing sesi O(1))"]
  Boot --> Punch["mpath-punch (strategi punching dual-stack, DualStackProfile dan koordinator)"]
  Boot --> PubIp["mpath-pubip (deteksi jaringan publik dual-stack, DHT IPv6 BT, dan pemantauan jaringan)"]
  Boot --> Ssh["mpath-ssh (kanal kontrol SSHv2 native hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (resolusi DoH multi-sumber dan penyaringan anti-pencemaran)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (state machine multi-peta sans-I/O)"]
  Hio --> Ctl["mpath-ctl (bootstrap kontrol dan pensinyalan terpadu)"]
  Hio --> Punch
  Hio --> Link["mpath-link (alamat tautan dan AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion dan enumerasi statis multi-strategi)"]

  Sim["mpath-sim (simulasi jaringan diskrit publish=false dan relay reuse)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinasi Lapis Kontrol dan Alur Punching

`mpath-ctl` hanya bergantung pada `mpath-codec` dan `thiserror`, tanpa mengaitkan klasifikasi NAT, strategi punching, atau lapis data. Berbagai pensinyalan diisolasi melalui amplop pesan terpadu `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` untuk ruang routing:

- `0x0000..=0x00FF`: inisialisasi sesi dan negosiasi meta-informasi multi-peta
- `0x0100..=0x01FF`: pertukaran profil kemampuan punching dan koordinasi anti-tabrakan kedua ujung
- `0x0200..=0x02FF`: pensinyalan punching multi-port Cone UDP secara terkoordinasi
- `0x0300..=0x03FF`: pensinyalan prediksi port NAT simetris dan punching pindai frekuensi
- `0x0400..=0x04FF`: pensinyalan koordinasi pembukaan TCP simultan
- `0x8000..=0xFFFF`: ekstensi kontrol kustom untuk layanan atas

```mermaid
sequenceDiagram
  participant A as Node A (mpath-hio / simulasi)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Node B

  A->>Ctl: pembentukan kanal kontrol (SSH stdio / relay / koneksi langsung)
  Ctl-->>B: pembentukan kanal kontrol andal dua arah
  Note over A,B: jalur cadangan siap, dapat membentuk sesi melalui RelayLink tanpa penantian

  par Fase 1: pertukaran profil dan penetapan peran (0x0100)
    A->>B: PunchProfile (NatType, alamat kandidat, local_nonce)
    B->>A: PunchProfile (NatType, alamat kandidat, remote_nonce)
  end
  Note over A,B: ketika kedua pihak memulai punching bersamaan, kebuntuan anti-tabrakan dipecah secara stateless dengan local_nonce > remote_nonce

  alt kondisi koneksi langsung terpenuhi
    Note over A,B: memilih strategi berdasarkan matriks NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: pensinyalan waktu terkoordinasi PunchStrategy::initiate
    B-->>A: respons PunchStrategy::respond dan pengikatan socket lokal
    A<-->B: deteksi konkuren pada handle yang sama dan validasi PunchPacket
    Note over A,B: handover tanpa pemindahan fd, menyerahkan Vec<PunchedPath> ke agregasi multi-peta mpath-core
  else tembok simetris memblokir atau backoff jalur timeout
    Note over A,B: masuk ke proteksi backoff dan daftar hitam, mempertahankan jalur cadangan RelayLink
  end
```

## Desain Asinkron dan Zero-Copy

- Pemindahan kepemilikan berbasis selesai: `AsyncLink<B: OwnedBuf>` mengembalikan kepemilikan buffer ke jalur aslinya melalui `send_to(dst, buf)` dan `recv_from(buf)`, bekerja sama dengan `SlabPage` dan `LocalSlabPool` untuk mencapai nol alokasi heap di keadaan stabil, secara otomatis mengaktifkan `UDP_SEGMENT` batch di Linux, dan berjalan mulus di Windows serta macOS.
- Pemisahan lapis kontrol dan lapis data: `ControlBootstrap` dan `ControlChannel` hanya bertanggung jawab atas pembentukan pensinyalan awal dan distribusi pesan tanpa kaitan, kompatibel dengan SSH stdio, relay, transmisi kustom, atau bootstrap koneksi langsung.
- Punching tercabut-pasang simetris: `PunchStrategy<B, H>` mengemas terpadu `initiate` di sisi aktif dan `respond` di sisi pasif; strategi Cone, Sym (termasuk arsitektur 84/25 socket EasyTier dan semburan port LCG siklus penuh), dan pembukaan TCP simultan semuanya digabung ke `mpath-punch`; `DualStackProfile` secara konkuren bersaing di empat kanal independen — IPv4 publik, IPv6 publik, IPv4 overlay/LAN (Tailscale / LAN), dan IPv6 overlay — sesi dibentuk pada kanal yang pertama berhasil, kanal lainnya ditambahkan secara online melalui agregasi panas `HioMpPathAdder`; deteksi MTU jalur membedakan keluarga IPv4 `1340->1472 B` dan IPv6/overlay `1200->1452 B`, dilengkapi proteksi `dont_frag_ok`, penyempitan batas atas nol RTT `EMSGSIZE`, dan deteksi lubang hitam aliran campuran untuk menurunkan derajat dan mendeteksi ulang sesuai kebutuhan.
- Multi-peta asinkron tanpa blocking dan penjadwalan keramaian per aliran: setiap jalur yang tersumbat dikeringkan secara asinkron oleh tugas TX independen, menghilangkan head-of-line blocking jalur lambat; `StreamClass` mengalokasikan `Highspeed` (gradasi latensi terpecah dari kehilangan paket acak, unbloking adaptif trTCM rate limiting untuk re-deteksi) untuk aliran throughput tinggi dan on-demand, serta `Smooth` untuk aliran sinkronisasi latar belakang, dilengkapi penjadwalan RTT heterogen ECF/BLEST untuk menghindari reordering blocking akibat pencampuran jalur publik dan terowongan latensi rendah; sub-jalur TCP yang mendeklarasikan `RELIABLE_STREAM` melompati retransmisi level paket dan pengendalian keramaian sekunder.

## Pemilihan Simulasi Jaringan dan Kerangka Bawaan

Perbandingan skema simulasi jaringan umum di Rust sebagai berikut:

| Skema                    | Mekanisme kerja                                                             | Lapisan aplikasi                                | Tingkat kesesuaian dengan `hio` dan state machine transmisi                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Jam virtual deterministik dan antrean yang dapat digabung                   | Protokol UDP / QUIC                             | Pendekatan paling dekat, tetapi tidak secara native mendukung `AsyncLink<OwnedBuf>` dan matriks NAT multi-peta                                                  |
| `turmoil`                | Menangkap `tokio::net` untuk menyuntikkan latensi dan kehilangan paket      | Layanan terdistribusi Tokio                     | Terikat `tokio`, tidak cocok untuk sans-I/O dan `hio`                                                                                                           |
| `madsim`                 | Mengganti runtime Tokio dan membajak jam serta sumber acak                  | Pengujian deterministik cluster Tokio           | Sangat terikat `tokio`, memperkenalkan kaitan runtime yang berat                                                                                                |
| `Linkem`                 | `netns` Linux dan NIC virtual kernel `netem`                                | Pengujian beban black-box biner asli Linux      | Bergantung pada hak root Linux, tidak dapat mereproduksi di macOS secara lokal dalam skala milidetik                                                            |
| [mpath-sim](./mpath-sim) | Jam peristiwa diskrit deterministik, `LinkProfile`, dan NAT virtual 9-state | Inti protokol, mesin punching, dan driver `hio` | Nol dependensi runtime eksternal, mendukung reproduksi skala milidetik dalam 10 detik untuk kehilangan paket WAN, pembatasan token bucket ISP, dan punching NAT |

Paket simulasi mengatur `publish = false` di `Cargo.toml`, masalah terlebih dahulu direproduksi dan diperbaiki secara offline di [mpath-sim](./mpath-sim), kemudian dilakukan pengujian publik multi-mesin.

## Daftar Modul

Workspace mencakup 17 paket berkoherensi tinggi, secara penuh mengaktifkan nol `Arc` / `Mutex` / variabel atomik dan gate statis `ihash` menyeluruh:

### Antarmuka Dasar dan Lapis Protokol

- [mpath-codec](./mpath-codec): pengode-pengurai biner, mendefinisikan `Reader`, `Writer`, `Encode`, dan `Decode`.
- [mpath-link](./mpath-link): model alamat tautan dan bit kapabilitas tanpa kaitan runtime, mendefinisikan `AsyncLink<B: OwnedBuf>` asinkron zero-copy.
- [mpath-ctl](./mpath-ctl): abstraksi pembentukan koneksi dan kanal pensinyalan lapis kontrol yang terdekopel, mendefinisikan `ControlBootstrap`, `ControlChannel`, `PeerEndpoint`, dan `ControlMsg` terpartisi.
- [mpath-doh](./mpath-doh): resolver DoH RFC 8484 multi-sumber berbasis `hio`, dengan whitelist IP bootstrap dalam dan luar negeri, hedging racing, dan penyaringan anti-pencemaran.
- [mpath-nat](./mpath-nat): model `NatType` 9-state, kode-urani STUN RFC 5389, `NatClassifier`, dan kode-urani stateless NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): deteksi IPv4 / IPv6 publik dual-stack, ekstraksi alamat terpartisi overlay (Tailscale/WireGuard), cold start DHT Mainline IPv6 BT (BEP 32 / BEP 42) dan cermin perguruan tinggi, pemantauan peristiwa putus koneksi lintas platform, serta cache SPSC lintas core.
- [mpath-obfs](./mpath-obfs): mendukung header pengaburan `ihash` supercepat (20 byte) dan AEAD satu-lintasan hardware `AES-128/256-GCM` / `AEGIS-128L` (32 byte), dikombinasikan dengan demultiplexing sesi `O(1)` dan jendela geser `2048` bit anti-pemutar-ulang.

### Pengendalian Keramaian, Inti, Punching, dan Lapis Runtime

- [mpath-cc](./mpath-cc): mesin pengendalian keramaian enumerasi statis multi-strategi (`Congestion` menaikkan `CoreState` bersama, mencakup strategi `Highspeed`, `Smooth`, `Balanced`, `Fixed`, serta hot-switching).
- [mpath-core](./mpath-core): state machine ARQ multi-peta murni sans-I/O, menyediakan ruang nomor paket independen, pelacakan in-flight ring `FlightRing` berkapasitas tetap, bitmap geser `RecvBitmap`, `SNACK` 64-bit lintas jalur, penurunan frekuensi `ACK_FREQUENCY`, penskip `SkipSeq`, bypass `RELIABLE_STREAM`, pengkloningan paket ekor mikro-redundan, dan jalur penerimaan zero-copy `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): koordinasi punching konkuren dual-stack dan implementasi multi-strategi, dengan `DualStackProfile`, `PunchCoordinator`, serta strategi Cone UDP (`0x0200`), pindai frekuensi prediksi NAT simetris (`0x0300`), dan pembukaan TCP simultan (`0x0400`).
- [mpath-hio](./mpath-hio): runtime asinkron zero-copy single-core dan pembawa transmisi berbasis `hio`, menyediakan `SlabPage`, `LocalSlabPool`, pengiriman-penerimaan batch dengan offload `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` bitmap 4-level, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` untuk penambahan jalur dinamis panas, serta pemulihan slot jalur mati dan `MpShardHandle`.
- [mpath-boot](./mpath-boot): lapis bootstrap punching 4-kanal dual-stack yang dapat digunakan kembali, UDP racing, pembukaan TCP simultan, agregasi panas, dan roaming, untuk koneksi langsung oleh alat atas seperti `msync` dan `bbb`.
- [mpath-ssh](./mpath-ssh): kanal kontrol SSHv2 asinkron yang diimplementasikan secara native di `hio`, mentransmisikan `ControlMsg` melalui stream standar tanpa perlu memunculkan proses `ssh` eksternal.

### Terminal Aplikasi, Mesin Sinkronisasi, dan Paket Simulasi

- [bbb-term](./bbb-term): state machine terminal tanpa dependensi runtime (parser VT, perhitungan perbedaan grid Screen, rendering inkremental ANSI, dan mesin echo perkiraan lokal).
- [bbb](./bbb): terminal interaktif multi-peta jaringan lemah lintas platform dan alat eksekusi perintah satu baris, menggabungkan punching semua-kanal `mpath-boot`, echo prediksi `bbb-term`, dan rekonekasi otomatis tanpa jeda.
- [msync](./msync): mesin sinkronisasi inkremental multi-peta berkecepatan tinggi berbasis chunking FastCDC, perbandingan ringkasan rentang, penerbitan inkremental nol RTT, `Rc<[ChunkMeta]>` dan `ComputePool` SPSC per core, pass-through adaptif `zstd`, bootstrap kontrol SSH, pool multi-port acak-tertetap sistem operasi, dan konkurensi UDP/TCP terdekopel.
- [mpath-sim](./mpath-sim): paket pengujian simulasi jaringan peristiwa diskrit deterministik, pembatasan token bucket ISP, relay reuse `ChannelData` `RelayLink`, NAT virtual 9-state, serta injeksi kegagalan end-to-end dan pengujian punching NAT (`publish = false`).
