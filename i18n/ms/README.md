# Seni Bina Penghantaran Pelbagai Laluan dan Pelbagai Pembawa

`mpath` ialah tumpukan protokol penghantaran pelbagai laluan bebas yang diorientasikan untuk nod rentas platform berkelewatan tinggi, kadar kehilangan pakej tinggi dan keupayaan pemprosesan lemah, menggunakan pemacu seragam gaya selesai/bersedia `hio` dan kolam penimbal salin sifar, mengasingkan penubuhan satah kawalan, penembusan NAT, penghantaran-penerimaan pelbagai pembawa dan kawalan kemacaman mengikut aliran menjadi keluarga krate boleh pertukar.

## Sempadan Modul dan Topologi Ketergantungan

```mermaid
flowchart TD
  App["Aplikasi atasan atau rangkaian maya"] --> Boot["mpath-boot (penembusan 4 saluran dwi-cangkuk, STUN, pembukaan serentak TCP dan panduan semula guna)"]
  Msync["msync (enjin sinkronisasi inkremental pelbagai laluan dan baris perintah)"] --> Boot
  Bbb["bbb (terminal rangkaian lemah pelbagai laluan rentas platform, ramalan tempatan dan sambungan semula tanpa sedar)"] --> Boot
  Bbb --> BbbTerm["bbb-term (penyelesai VT mesin keadaan tulen, sinkronisasi perbezaan dan ramalan tempatan)"]
  Boot --> Hio["mpath-hio (masa laksana salin sifar hio, pembawa UDP/TCP dan lapisan pemasangan)"]
  Boot --> Obfs["mpath-obfs (kekeliruan aliran berasaskan ihash dan nyeraian sesi O(1))"]
  Boot --> Punch["mpath-punch (strategi penembusan dwi-cangkuk, DualStackProfile dan penyeleras)"]
  Boot --> PubIp["mpath-pubip (sonda alamat awam dwi-cangkuk, DHT IPv6 BT dan perhentian rangkaian)"]
  Boot --> Ssh["mpath-ssh (saluran kawalan SSHv2 hio tulen)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (penyelesaian DoH pelbagai sumber dan penapisan anti-peracunan)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (mesin keadaan pelbagai laluan sans-I/O)"]
  Hio --> Ctl["mpath-ctl (panduan kawalan dan isyarat seragam)"]
  Hio --> Punch
  Hio --> Link["mpath-link (alamat pautan dan AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion dan enum statik pelbagai strategi)"]

  Sim["mpath-sim (simulasi rangkaian diskrit publish=false dan relai semula guna)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Penyelarasan Lapis Kawalan dan Alur Penembusan

`mpath-ctl` bergantung hanya kepada `mpath-codec` dan `thiserror`, tidak dikaitkan dengan pengelasan NAT, strategi penembusan atau satah data. Pelbagai isyarat diasingkan ruang laluan melalui sampul mesej seragam `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: inisialisasi sesi dan rundingan maklumat meta pelbagai laluan
- `0x0100..=0x01FF`: pertukaran profil keupayaan penembusan dan penyelarasan anti-perlanggaran hujung dwi
- `0x0200..=0x02FF`: isyarat penembusan koperatif pelbagai port Cone UDP
- `0x0300..=0x03FF`: isyarat penembusan ramalan port NAT simetri dan sapuan frekuensi
- `0x0400..=0x04FF`: isyarat penyelarasan pembukaan serentak TCP
- `0x8000..=0xFFFF`: peluasan kawalan ditetapkan sendiri oleh perniagaan atasan

```mermaid
sequenceDiagram
  participant A as Nod A (mpath-hio / simulasi)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nod B

  A->>Ctl: Tubuh saluran kawalan (SSH stdio / relai / sambungan terus)
  Ctl-->>B: Tegak saluran kawalan dua hala yang boleh dipercayai
  Note over A,B: Laluan teras sedia, boleh menubuh sesi melalui RelayLink tanpa menunggu

  par Fasa 1: Pertukaran profil dan penghakiman peranan (0x0100)
    A->>B: PunchProfile (NatType, alamat calon, local_nonce)
    B->>A: PunchProfile (NatType, alamat calon, remote_nonce)
  end
  Note over A,B: Apabila kedua-dua pihak memulakan penembusan serentak, kemacetan anti-perlanggaran dipecahkan secara stateless mengikut local_nonce > remote_nonce

  alt Syarat sambungan terus dipenuhi
    Note over A,B: Pilih strategi mengikut matriks NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate koordinasi pensinyalan berjadual
    B-->>A: Respons PunchStrategy::respond dan ikat soket tempatan
    A<-->B: Sonda serentak pada pemegang yang sama dan pengesahan PunchPacket
    Note over A,B: Serah Vec<PunchedPath> ke pengagregatan pelbagai laluan mpath-core tanpa tukar fd
  else Dinding simetri disekat atau laluan luput masa kemunduran
    Note over A,B: Masuk kemunduran dan perlindungan senarai hitam, kekalkan laluan teras RelayLink
  end
```

## Reka Bentuk Serentak dan Salin Sifar

- Pemilikan gaya selesai: `AsyncLink<B: OwnedBuf>` memulangkan pemilikan penimbal melalui laluan asal dengan `send_to(dst, buf)` dan `recv_from(buf)`, digandingkan dengan `SlabPage` dan `LocalSlabPool` untuk mencapai alokasi heap sifar dalam keadaan mantap, dengan `UDP_SEGMENT` borong diaktifkan secara automatik pada Linux dan beroperasi tanpa cela pada Windows dan macOS.
- Satah kawalan dan satah data diasingkan: `ControlBootstrap` dan `ControlChannel` hanya bertanggungjawab untuk penubuhan isyarat awal dan pengedaran mesej tanpa pengikatan, sesuai dengan panduan SSH stdio, relai, penghantaran ditetapkan sendiri atau sambungan terus.
- Penembusan boleh pertukar simetri: `PunchStrategy<B, H>` membungkus seragam hujung aktif `initiate` dan hujung pasif `respond`; strategi Cone, Sym (termasuk susunan soket EasyTier 84/25 dan injeksi port LCG kitaran penuh) dan pembukaan serentak TCP semua digabungkan ke `mpath-punch`; `DualStackProfile` bersaing secara serentak dan berserta pada empat saluran bebas: alamat awam IPv4, alamat awam IPv6, IPv4 rangkaian lipatan/jaringan dalaman (Tailscale / LAN) dan IPv6 rangkaian lipatan; laluan pertama yang berjaya terus menubuh sesi, saluran selebihnya diagregasikan secara langsung dan panas melalui `HioMpPathAdder`; MTU laluan menggunakan penerokaan berasingan keluarga IPv4 `1340->1472 B` dan IPv6/rangkaian lipatan `1200->1452 B`, digabungkan dengan perlindungan `dont_frag_ok`, pengurangan had atas RTT sifar `EMSGSIZE` dan pengesanan lokek aliran campur untuk menurunkan tahap dan meneroka semula mengikut keperluan.
- Pengagihan pelbagai laluan tanpa halangan serentak dan kawalan kemacaman mengikut aliran: setiap laluan tersekat dikosongkan secara serentak oleh tugas TX bebas, menghapuskan halangan hujung barisan laluan perlahan; `StreamClass` mengagihkan `Highspeed` untuk aliran throughput tinggi dan permintaan (pengasingan gradien kelewatan dan kehilangan pakej rawak, pembongkaran semula penerokaan penyesuai had laju trTCM), mengagihkan `Smooth` untuk aliran sinkronisasi latar, dan digandingkan dengan pengagihan RTT heterogen ECF/BLEST untuk mengelakkan pencampuran aliran awam dan terowong kelewatan rendah yang mencetuskan halangan susun semula; sub-laluan TCP yang menyatakan `RELIABLE_STREAM` melangkau penghantaran semula peringkat pakej dan kawalan kemacaman sekunder.

## Pilihan Simulasi Rangkaian dan Rangka Kerja Bawaan

Perbandingan cadangan simulasi rangkaian lazim dalam Rust adalah seperti berikut:

| Cadangan                 | Mekanisme operasi                                                     | Lapisan boleh guna                                | Kecocokan dengan `hio` dan mesin keadaan penghantaran                                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Jam maya deterministik dan barisan boleh ganding                      | Tumpukan protokol UDP / QUIC                      | Pendekatan paling hampir, tetapi tidak serasi tulen dengan `AsyncLink<OwnedBuf>` dan matriks NAT pelbagai laluan                                                          |
| `turmoil`                | Tangkap `tokio::net` dan suntik kelewatan serta kehilangan pakej      | Perkhidmatan tabur Tokio                          | Terikat pada `tokio`, tidak sesuai untuk sans-I/O dan `hio`                                                                                                               |
| `madsim`                 | Ganti masa laksana Tokio dan rampas jam serta sumber rawak            | Ujian deterministik kluster Tokio                 | Terikat kuat pada `tokio`, memperkenalkan pengikatan masa laksana berat                                                                                                   |
| `Linkem`                 | `netns` Linux dan kad rangkaian maya teras `netem`                    | Ujian beban kotak hitam binari sebenar Linux      | Bergantung pada kebenaran root Linux, tidak boleh direplikasi pada peringkat milisaat tempatan macOS                                                                      |
| [mpath-sim](./mpath-sim) | Jam acara diskrit deterministik, `LinkProfile` dan NAT maya 9 keadaan | Teras protokol, mesin penembusan dan pemacu `hio` | Sifar ketergantungan masa laksana luaran, menyokong replikasi milisaat dalam 10s bagi kehilangan pakej rangkaian luas, penghadhan laju baldi token ISP dan penembusan NAT |

Pakej simulasi menetapkan `publish = false` dalam `Cargo.toml`; masalah didahulukan untuk direplikasi dan diperbaiki secara luar talian dalam [mpath-sim](./mpath-sim), kemudian ujian sebenar alamat awam pelbagai mesin dilakukan.

## Senarai Modul

Ruang kerja mengandungi 17 pakej berkepadatan tinggi, dengan sifar `Arc` / `Mutex` / pemboleh ubah atomi dan pintu statik penuh `ihash` diaktifkan:

### Antaramuka Asas dan Lapis Protokol

- [mpath-codec](./mpath-codec): Penodekod binari, mendefinisikan `Reader`, `Writer`, `Encode` dan `Decode`.
- [mpath-link](./mpath-link): Model alamat pautan dan bit keupayaan tanpa pengikatan masa laksana, mendefinisikan `AsyncLink<B: OwnedBuf>` serentak salin sifar.
- [mpath-ctl](./mpath-ctl): Abstrak penubuhan satah kawalan dan saluran isyarat yang diasingkan, mendefinisikan `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` dan `ControlMsg` berdomain.
- [mpath-doh](./mpath-doh): Penyelesai DoH RFC 8484 pelbagai sumber berasaskan `hio`, dengan senarai putih IP panduan dalam dan luar negara, perlumbaan lindung dan penapisan peracunan terbina dalam.
- [mpath-nat](./mpath-nat): Model `NatType` 9 keadaan, penodekod STUN RFC 5389, `NatClassifier` dan penodekod stateless NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Sonda IPv4 / IPv6 alamat awam dwi-cangkuk, pengesanan berjejak alamat rangkaian lipatan (Tailscale/WireGuard), DHT Mainline IPv6 BT (BEP 32 / BEP 42) dan permulaan sejuk cermin universiti, perhentian acara putus talian rentas platform dan kekangan SPSC rentas teras.
- [mpath-obfs](./mpath-obfs): Menyokong kepala kekeliruan `ihash` berkelajuan tinggi (20 byte) dan AEAD perisian tunggal `AES-128/256-GCM` / `AEGIS-128L` (32 byte), digabungkan dengan nyeraian sesi `O(1)` dan tetingkap gelongsor `2048` bit anti-ulang putar.

### Kawalan Kemacaman, Teras, Penembusan dan Lapis Masa Laksana

- [mpath-cc](./mpath-cc): Enjin kawalan kemacaman enum statik pelbagai strategi (`Congestion` mengesahkan `CoreState` bersama, meliputi strategi `Highspeed`, `Smooth`, `Balanced`, `Fixed` dan pertukaran panas).
- [mpath-core](./mpath-core): Mesin keadaan ARQ pelbagai laluan tulen sans-I/O, menyediakan ruang nombor pakej bebas, pengesanan dalam peredaran `FlightRing` gelung berpanjang tetap, petak gelung `RecvBitmap`, `SNACK` 64-bit rentas laluan, penurunan kekerapan `ACK_FREQUENCY`, persaraan `SkipSeq`, jalur sisi `RELIABLE_STREAM`, klon pakej hujung mikro-rundusan dan laluan penerimaan salin sifar `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): Penyelarasan penembusan serentak dwi-cangkuk dan pelaksanaan pelbagai strategi, dengan `DualStackProfile` dan `PunchCoordinator` terbina dalam serta strategi Cone UDP (`0x0200`), ramalan sapuan frekuensi NAT simetri (`0x0300`) dan pembukaan serentak TCP (`0x0400`).
- [mpath-hio](./mpath-hio): Masa laksana serentak salin sifar teras tunggal dan pembawa penghantaran berasaskan `hio`, menyediakan `SlabPage`, `LocalSlabPool`, penghantaran-penerimaan borong dan muat turun `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` petak gelung 4 tahap, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, penambahan laluan dinamik panas `HioMpPathAdder` serta pemulihan slot laluan mati dan `MpShardHandle`.
- [mpath-boot](./mpath-boot): Lapis panduan boleh semula guna untuk penembusan 4 saluran dwi-cangkuk, perlumbaan UDP, pembukaan serentak TCP, pengagregatan panas dan penjelmaan, untuk sambungan terus oleh alat atasan seperti `msync` dan `bbb`.
- [mpath-ssh](./mpath-ssh): Saluran satah kawalan SSHv2 serentak dilaksanakan secara tulen berasaskan `hio`, membolehkan penghantaran `ControlMsg` melalui aliran piawai tanpa perlu menghasilkan proses `ssh` luaran.

### Terminal Aplikasi, Enjin Sinkronisasi dan Pakej Simulasi

- [bbb-term](./bbb-term): Mesin keadaan terminal tanpa ketergantungan masa laksana (penyelesai VT, pengiraan perbezaan grid Skrin, litar semula inkremental ANSI dan enjin gema ramalan tempatan).
- [bbb](./bbb): Terminal interaksi pelbagai laluan rangkaian lemah rentas platform dan alat laksana perintah baris tunggal, menggabungkan penembusan semua saluran `mpath-boot`, gema ramalan `bbb-term` dan sambungan semula automatik tanpa cela.
- [msync](./msync): Enjin sinkronisasi inkremental berkelajuan tinggi pelbagai laluan berasaskan pembahagian blok FastCDC, perbandingan ringkasan julat, dorongan inkremental RTT sifar, `Rc<[ChunkMeta]>` dan `ComputePool` SPSC setiap teras, pengaliran `zstd` penyuai, panduan kawalan SSH, kolam pelbagai port tetap rawak sistem operasi dan pengagihan UDP/TCP serentak yang diasingkan.
- [mpath-sim](./mpath-sim): Pakej ujian simulasi rangkaian acara diskrit deterministik, penghadhan laju baldi token ISP, relai semula guna `RelayLink` `ChannelData`, NAT maya 9 keadaan dan penyuntikan kerosakan hujung-ke-hujung serta ujian penembusan NAT (`publish = false`).
