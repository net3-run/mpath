# Jaringan Deterministik dan Simulator NAT

`mpath-sim` memungkinkan protokol multipath berjalan sepenuhnya di memori: jam virtual memajukan peristiwa diskret, gateway NAT 9 keadaan menentukan pemetaan dan penyaringan, serta tautan menerapkan latensi, kehilangan paket, dan pembatasan kecepatan sesuai konfigurasi. Satu set kode yang sama dapat menyelesaikan skenario WAN berdurasi menit dalam hitungan milidetik dengan hasil yang dapat direproduksi.

Alat ini tidak terikat pada kartu jaringan fisik dan tidak bergantung pada runtime asinkron. Melalui `SimWorld`, ia mengekspos node, socket, tautan, serta host untuk hole punching, sehingga dapat langsung digerakkan oleh pengujian unit dan kasus regresi.

## Penggunaan dan Antarmuka

```rust
//! Menunjukkan penyelesaian handshake dan pengiriman satu aliran dalam jaringan virtual deterministik.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Benih tetap membuat kehilangan paket, jitter, dan penjadwalan waktu sepenuhnya dapat direproduksi
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Mengikat socket virtual dan memperoleh alamat publik server
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Memajukan waktu virtual 2 ms setiap kali hingga kedua belah pihak menyelesaikan handshake
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Mengirim satu aliran dan membacanya di sisi lain, lalu mengakhiri dengan FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Waktu virtual {:?} menerima {} byte", world.elapsed(), got.len());
  Ok(())
}
```

Kode lengkap tersedia di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` membuat handle dunia yang dapat dikloning; benih dan urutan operasi yang sama akan menghasilkan hasil yang sama.

- `add_node` / `add_node_with_nat`: menambahkan node beserta perilaku NAT, lalu mengembalikan ID node.
- `bind_socket` / `bind_socket_with_mtu`: mengikat socket UDP atau TCP virtual pada node.
- `node_pub_addr`: mengambil alamat publik node setelah pemetaan NAT.
- `set_node_profile` / `set_socket_profile`: mengganti parameter tautan.
- `set_blackout` / `set_socket_blackout`: menyimulasikan gangguan tautan.
- `rebind_nat`: membuat node mengganti IP publik untuk menyimulasikan skenario roaming.
- `node_stat`: membaca jumlah kumulatif pengiriman dan penerimaan, kehilangan paket, serta hitungan ECN.
- `now` / `elapsed` / `advance_by` / `step`: memajukan waktu virtual.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: menangkap paket dan melacak jejak header setiap paket.

### `LinkProfile`

Mendeskripsikan karakteristik fisik dan operator dari satu tautan satu arah; nilai defaultnya adalah tautan bersih dengan latensi 20 ms:

- `prop_delay`, `jitter`: latensi propagasi dan jitter seragam.
- `bw_bps`, `queue_byte_cap`: bandwidth bottleneck DropTail dan batas ukuran antrean.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: token bucket satu atau dua laju yang dapat membuang paket atau menandai ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: kehilangan paket independen serta kehilangan paket beruntun Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: pengurutan ulang paket serta lonjakan latensi heavy-tail.
- `ack_compress_span`: menggabungkan ACK kecil.
- `blackout`, `block_udp`, `mtu`: memutus tautan, hanya memblokir UDP, serta lubang hitam MTU jalur.
- `codel_target`, `codel_interval`, `codel_ecn`: manajemen antrean aktif CoDel.
- `tcp_rto`: waktu tunggu retransmisi setelah segmen TCP andal hilang.

`SimLinkStat` merangkum jumlah byte dan paket yang dikirim serta diterima di setiap arah, beserta penyebab kehilangan paket seperti acak, antrean, token bucket, NAT, MTU, CoDel, dan lubang hitam, serta penanda ECN dan jumlah retransmisi TCP.

### `SimNat`

`SimNat` adalah gateway keadaan nyata yang merutekan berdasarkan `NatType`: untuk NAT cone, ia memelihara pemetaan yang tidak bergantung pada endpoint; untuk NAT symmetric, ia mengalokasikan port berdasarkan tupel sumber dan tujuan, serta menerapkan penyaringan masuk yang tidak bergantung pada endpoint, bergantung pada alamat, atau bergantung pada port. `with_port_range` dapat mempersempit atau memperluas ruang port pemetaan untuk menciptakan skenario symmetric yang ketat.

### Menggerakkan Sesi

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: memajukan pengiriman, penerimaan, dan timer dari sepasang sesi.
- `drive_flow_li(world, flow_li, step)`: memajukan beberapa `SimFlow` secara bersamaan yang berbagi node bottleneck yang sama.
- `run_pair(world, future_a, future_b, max_sim_dur)`: melakukan polling dua future secara konkuren dalam waktu virtual, cocok untuk proses asinkron seperti hole punching.

### Hole Punching dan Relai

`world.host(node_id)` mengembalikan `SimPunchHost` yang mengimplementasikan `mpath_punch::PunchHost`, sehingga strategi hole punching nyata dapat dijalankan pada node simulasi. `SimControlPair::new(world, ep_a, ep_b, one_way)` menghasilkan sepasang saluran kontrol dengan latensi propagasi, sekaligus mengimplementasikan `ControlChannel` dan `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` menambahkan header `ChannelData` berukuran 4 byte ke tautan apa pun untuk mereplikasi lalu lintas relai berdasarkan saluran; `RelayQueue::push_drop_oldest` dan `PushOutcome` menyediakan antrean berbatas serta kebijakan pembuangan, sedangkan `ChannelDataHdr` bertanggung jawab atas pengekodan dan penyesuaian header.

### Penangkapan Paket dan Pelacakan

`PcapWriter` dapat menulis dalam format libpcap agar mudah diperiksa menggunakan Wireshark; `SimPacketTrace` mencatat node, jenis paket, nomor urut, dan panjang setiap paket yang telah dikirim, sehingga dapat digunakan untuk memverifikasi overhead dan rasio FEC.

### Crate Terkait

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sesi sans-I/O yang diuji.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstraksi tautan dan penyangga.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definisi tipe NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Menjalankan strategi penembusan di host simulasi.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementasi sesi yang sama pada runtime nyata.
