# Protokol Penghantaran Reliabel Laluan Berganda

`MpSession` ialah mesin keadaan penghantaran reliabel laluan berganda tanpa I/O: pemanggil memasukkan data gram diterima dan `Instant`, kemudian mengambil data gram yang menunggu penghantaran. Pegangan, ruang nombor pakej bebas untuk setiap laluan, penghantaran semula terpilih rentang laluan, jadual aliran dan kawalan kesesakan semuanya dilakukan dalam mesin keadaan tersebut.

Dalam sesi yang sama, saluran penghantaran `Control` / `Highspeed` / `Smooth` boleh dipilih mengikut aliran; setiap laluan mengekalkan dua saluran kawalan kesesakan—berkelajuan tinggi dan lancar; laluan boleh ditambah, ditamatkan, diambil alih di tempat asal dan diikat semula, digunakan untuk NIC berganda, penjelajahan dan peralihan kegagalan.

Teras tidak bergantung pada masa eksekusi tak serentak. Format wayar menggunakan semula [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritma kesesakan menggunakan semula [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), pemandu tak serentak lihat [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dan [hio](https://atomgit.com/net3/hio).

## Prestasi

${ ./bench/overview.md }

## Penggunaan dan Antara Muka

```rust
//! Menunjukkan cara membina dua hujung lawan `MpSession` bebas masa eksekusi pada barisan gelung balik memori, dan bertukar data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Ambil data gram yang menunggu penghantaran pada pusingan ini, hantar berpakej kepada hujung lawan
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

  // Pelayan menetapkan port tempatan terlebih dahulu, klien secara aktif menambah laluan pelayan
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Pegangan pergi-balik, sehingga kedua-dua belah masuk ke Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Buka aliran berurutan berkelajuan tinggi, tulis dan tamat
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Pandu hujung lawan menyusun semula, ambil blok lengkap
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

`new(role, cfg, local_port_li, now)` mewujudkan sesi; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` mempertikaikan keadaan sambungan.

Portal data masuk ialah `on_datagram(path_id, &[u8], now)` dan tanpa salinan `on_datagram_bytes(path_id, Bytes, now)`, nilai pemulangan ialah bilangan bait yang digunakan. Portal data keluar ialah `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, atau menggunakan `poll_transmit_into` daripada `TxSink` untuk menulis di tempat asal ke kolam penimbal pemanggil. `next_timer(now)` memulangkan detik seterusnya yang perlu dipandu.

Antara muka aliran: `open_stream(class, ordered)` mewujudkan aliran, `queue_send` / `queue_send_or_return` menulis, `finish_stream` menamatkan penghantaran, `poll_chunk` mengambil `Chunk { stream, data, fin }`, `set_stream_class` boleh menukar saluran di tempat asal bagi aliran aktif.

Data gram tidak reliabel peringkat sesi diproses oleh `max_datagram_payload`, `queue_datagram` dan `poll_datagram`.

### Pengurusan Laluan

`add_path` / `add_path_with_caps` / `add_path_with_meta` menambah laluan dan memulangkan nombor laluan. `add_path_with_meta` memilih MTU asal dan had pengesanan mengikut keluarga alamat: IPv4 bermula dari 1340 bait, had 1472, IPv6 bermula dari 1200 bait, had 1452, penunjuk jalur besar boleh hingga 8972. Jika membawa `MAY_FRAGMENT`, langkau pengesanan ke atas; jika tiada pemejangan disokong, `on_path_emsgsize` memperkecil had atas dengan RTT sifar, kemudian jelajahi ke atas mengikut tapak dan langkah henti awal. Jika pakej kecil normal tetapi pakej besar hilang berturut-turut, tentukan sebagai lubang hitam, turunkan kembali ke 1200 kemudian undur dan jelajahi semula mengikut 3, 8, 15, 30 saat.

- `add_path_at` mengambil alih slot ditamatkan di tempat asal dengan talian baharu, mengekalkan keadaan nombor pakej talian.
- `retire_path` / `retire_stale_path` menamatkan laluan yang ditunjuk atau yang tidak berbalas dalam jangka panjang, `free_path_slot_cnt` mempertikaikan slot yang boleh dipulihkan.
- `rebind_path` mengikat semula hujung lawan selepas alamat berubah, `find_rebind_path` mencari laluan yang boleh diikat semula.
- `on_path_lost` menanda laluan hilang, `drain_path` menutup selepas mengosongkan pakej dalam perjalanan.
- `register_peer_addr` / `is_known_peer` mengurus alamat hujung lawan yang boleh diterima, `observed_addr` / `announce_observed_addr` mengendalikan alamat pemerhatian NAT.

### Aliran, Kesesakan dan Data Gram

`StreamClass` dibahagikan kepada `Control` (penyebaran isyarat dan katalog), `Highspeed` (kumpulan hadapan) dan `Smooth` (belakang dan kelewatan rendah); susunan jadual ialah `Control > Highspeed > Smooth`, `Smooth` mengekalkan had bawah anti-lapar. `set_congestion_mode(mode, now)` menukar mod `mpath-cc` bagi semua laluan tidak reliabel.

`PathState` ialah `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` memutuskan sama ada masih boleh memikul trafik. `CloseReason` membezakan penutupan normal, masa tamat, sibuk, ralat protokol, penolakan, tidak sepadan versi dan tidak sepadan sesi.

### Pemerhatian

`stats()` memulangkan `SessionStats`, merangkumi keadaan, nombor sesi, bilangan laluan, bilangan laluan aktif, bait tetingkap dan dalam perjalanan, kadar penghantaran dan kadar penajeman, `srtt` minimum, kelewatan barisan maksimum, kadar kehilangan pakej terburuk, bilangan pakej penghantaran semula, penimbal penerimaan dan barisan penghantaran.

`path_stat_into(&mut Vec<PathStat>)` mengisi paparan laluan demi laluan, medan merangkumi `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` menyediakan pertanyaan tunggal.

### Format Wayar dan FEC

Modul `wire` mengekspor kepala pakej 11 bait, bingkai boleh gabung, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` dan jenis `PacketKind`, boleh dibina atau diperiksa tanpa sesi.

Modul `fec` mengekspor `FecEncoder`, `FecDecoder` dan `FecParityFrame`, menyediakan pengesahan ralaan hadapan berkelompok di luar sesi; `fec_group_len` dan `fec_parity_cnt` dalam `MpConfig` mengawal nisbah lalai dalam sesi.

### Konfigurasi

| Medan                              | Nilai Lalai    | Maksud                                          |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU asal dan had                                |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Tetingkap sesi                                  |
| `path_max`                         | 32             | Had laluan                                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Pengesahan berkelewatan dan berfrekuensi rendah |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Masa tamat penyelenggaraan hayat dan rehat      |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | Kumpulan FEC dan bilangan pakej pengesahan      |
| `cc`                               | Lalai          | Konfigurasi kawalan kesesakan laluan            |

## Butiran Penilaian Prestasi

${ ./bench/detail.md }
