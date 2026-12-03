# Protokol Transfer Andal Multi-Jalur

`MpSession` adalah state machine transfer andal multi-jalur tanpa I/O: pemanggil memasukkan datagram yang diterima beserta `Instant`, lalu mengeluarkan datagram yang akan dikirim. Handshake, ruang nomor paket independen per jalur, retransmisi selektif antar-jalur, penjadwalan aliran, dan kontrol kongesti semuanya diselesaikan dalam state machine.

Satu sesi dapat memilih saluran pengirim `Control` / `Highspeed` / `Smooth` per aliran; setiap jalur memelihara dua saluran kontrol kongesti: kecepatan tinggi dan halus; jalur dapat ditambahkan, dipensiunkan, diambil alih di tempat, dan diikat ulang, digunakan untuk multi-NIC, roaming, dan failover.

Inti tidak bergantung pada runtime asinkron. Format kawat memutilisasi [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritma kongesti memutilisasi [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), penggerak asinkron lihat [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dan [hio](https://atomgit.com/net3/hio).

## Kinerja

${ ./bench/overview.md }

## Penggunaan dan Antarmuka

```rust
//! Demonstrasi membangun dua peer `MpSession` tanpa runtime pada antrean loopback memori, dan bertukar data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Ambil datagram yang akan dikirim di ronde ini, serahkan per paket ke peer
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Server menetapkan port lokal di awal, client aktif menambahkan jalur server
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handshake bolak-balik, hingga kedua pihak masuk Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Buka aliran berurutan kecepatan tinggi, tulis dan selesaikan
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Aktifkan rekonstruksi peer, ambil chunk lengkap
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` membuat sesi; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` mengkueri status koneksi.

Masukan data adalah `on_datagram(path_id, &[u8], now)` dan zero-copy `on_datagram_bytes(path_id, Bytes, now)`, nilai pengembalian adalah jumlah byte yang dikonsumsi. Keluaran data adalah `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, atau menggunakan `poll_transmit_into` dari `TxSink` untuk menulis langsung ke buffer pool pemanggil. `next_timer(now)` mengembalikan waktu yang perlu diaktifkan berikutnya.

Antarmuka aliran: `open_stream(class, ordered)` membuat aliran, `queue_send` / `queue_send_or_return` menulis, `finish_stream` mengakhiri pengiriman, `poll_chunk` mengeluarkan `Chunk { stream, data, fin }`, `set_stream_class` dapat mengubah saluran aliran aktif di tempat.

Datagram tidak andal tingkat sesi ditangani oleh `max_datagram_payload`, `queue_datagram`, dan `poll_datagram`.

### Pengelolaan Jalur

`add_path` / `add_path_with_caps` / `add_path_with_meta` menambah jalur dan mengembalikan nomor jalur. `add_path_with_meta` memilih MTU awal dan batas eksplorasi berdasarkan keluarga alamat: IPv4 mulai dari 1340 byte, batas atas 1472; IPv6 mulai dari 1200 byte, batas atas 1452; petunjuk jumbo frame dapat mencapai 8972. Dengan `MAY_FRAGMENT`, lewati eksplorasi ke atas; jika mendukung tanpa fragmen, `on_path_emsgsize` mempersempit batas atas dengan nol RTT, lalu eksplorasi ke atas dengan langkah awal dan berhenti dini. Jika paket kecil normal tetapi paket besar hilang beruntun, tentukan sebagai lubang hitam, kembalikan ke 1200 lalu eksplorasi ulang dengan backoff 3, 8, 15, 30 detik.

- `add_path_at` mengambil alih slot pensiun di tempat dengan tautan baru, mempertahankan status nomor paket jalur.
- `retire_path` / `retire_stale_path` memensiunkan jalur tertentu atau jalur yang lama tidak responsif, `free_path_slot_cnt` mengkueri slot yang dapat dibebaskan.
- `rebind_path` mengikat ulang peer setelah perubahan alamat, `find_rebind_path` mencari jalur yang dapat diikat ulang.
- `on_path_lost` menandai jalur sebagai hilang, `drain_path` menutup setelah menguras paket in-flight.
- `register_peer_addr` / `is_known_peer` memelihara alamat peer yang dapat diterima, `observed_addr` / `announce_observed_addr` menangani alamat NAT yang teramati.

### Arus, Kongesti, dan Datagram

`StreamClass` dibagi menjadi `Control` (sinyal dan direktori), `Highspeed` (batch foreground), dan `Smooth` (background dan latensi rendah); urutan penjadwalan `Control > Highspeed > Smooth`, `Smooth` memelihara batas bawah anti kelaparan. `set_congestion_mode(mode, now)` mengubah mode `mpath-cc` untuk semua jalur non-andal.

`PathState` adalah `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` menentukan apakah masih dapat memikul lalu lintas. `CloseReason` membedakan penutupan normal, timeout, sibuk, kesalahan protokol, penolakan, ketidakcocokan versi, dan ketidakcocokan sesi.

### Pengamatan

`stats()` mengembalikan `SessionStats`, mencakup status, nomor sesi, jumlah jalur, jumlah jalur aktif, jendela dan byte in-flight, laju pengiriman dan laju pacing, `srtt` minimum, antrean maksimum, laju kehilangan terburuk, jumlah paket retransmisi, buffer penerima, dan antrean pengirim.

`path_stat_into(&mut Vec<PathStat>)` mengisi snapshot per-jalur, field mencakup `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` menyediakan kueri tunggal.

### Format Kawat dan FEC

Modul `wire` mengekspor header paket 11 byte, frame yang dapat digabungkan, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason`, dan `PacketKind` serta tipe lainnya, dapat membangun atau memeriksa paket data terlepas dari sesi.

Modul `fec` mengekspor `FecEncoder`, `FecDecoder`, dan `FecParityFrame`, menyediakan koreksi kesalahan forward per grup di luar sesi; `fec_group_len` dan `fec_parity_cnt` dari `MpConfig` mengontrol rasio default dalam sesi.

### Konfigurasi

| Field                              | Nilai Default  | Arti                                        |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU awal dan batas atas                     |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Jendela sesi                                |
| `path_max`                         | 32             | Batas atas jalur                            |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Konfirmasi tertunda dan penurunan frekuensi |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive dan timeout idle                  |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | Panjang grup FEC dan jumlah paket paritas   |
| `cc`                               | default        | Konfigurasi kontrol kongesti jalur          |

## Rincian Evaluasi Kinerja

${ ./bench/detail.md }
