# Rangkaian deterministik dan simulator NAT

`mpath-sim` membolehkan protokol berbilang laluan dijalankan dalam memori semata-mata: jam maya memajukan peristiwa diskret, gerbang NAT 9 keadaan menentukan pemetaan dan penapisan, manakala pautan mengenakan kependaman, kehilangan paket dan pengehadan kadar mengikut konfigurasi. Kod yang sama boleh menyelesaikan senario WAN bertaraf minit dalam masa milisaat dengan hasil yang boleh diulang.

Ia tidak terikat pada kad rangkaian sebenar dan tidak bergantung pada masa jalan asinkron. Melalui `SimWorld`, ia mendedahkan nod, soket, pautan dan hos penembusan untuk dipacu secara langsung oleh ujian unit dan kes regresi.

## Penggunaan dan antara muka

```rust
//! Menunjukkan cara melengkapkan jabat tangan dan menghantar satu aliran dalam rangkaian maya deterministik.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Benih tetap menjadikan kehilangan paket, gegaran dan pemasaan boleh diulang sepenuhnya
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

  // Ikat soket maya dan dapatkan alamat awam pelayan
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Majukan masa maya sebanyak 2 ms setiap kali sehingga kedua-dua pihak melengkapkan jabat tangan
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

  // Hantar satu aliran dan baca di hujung lawan, kemudian tamatkan dengan FIN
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
  println!("Masa maya {:?} menerima {} bait", world.elapsed(), got.len());
  Ok(())
}
```

Kod penuh boleh didapati di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` mencipta pemegang dunia yang boleh diklon; benih dan urutan operasi yang sama menghasilkan hasil yang sama.

- `add_node` / `add_node_with_nat`: menambah nod dan tingkah laku NAT, lalu mengembalikan ID nod.
- `bind_socket` / `bind_socket_with_mtu`: mengikat soket UDP atau TCP maya pada nod.
- `node_pub_addr`: mendapatkan alamat awam nod selepas pemetaan NAT.
- `set_node_profile` / `set_socket_profile`: menggantikan parameter pautan.
- `set_blackout` / `set_socket_blackout`: mensimulasikan gangguan pautan.
- `rebind_nat`: membolehkan nod menukar alamat IP awam untuk meniru senario perayauan.
- `node_stat`: membaca jumlah terkumpul penghantaran dan penerimaan, kehilangan paket serta kiraan ECN.
- `now` / `elapsed` / `advance_by` / `step`: memajukan masa maya.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: menangkap paket dan menjejaki pengepala paket.

### `LinkProfile`

Menerangkan ciri fizikal dan pengendali bagi pautan sehala; nilai lalai ialah pautan bersih dengan kependaman 20 ms:

- `prop_delay`, `jitter`: kependaman perambatan dan gegaran seragam.
- `bw_bps`, `queue_byte_cap`: lebar jalur kekangan DropTail dan had atas baris gilir.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: tong token kadar tunggal atau kadar dwi yang boleh kehilangan paket atau menanda ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: kehilangan paket bebas serta kehilangan paket berkelompok Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: penyusunan semula paket serta puncak kependaman ekor berat.
- `ack_compress_span`: menggabungkan ACK kecil.
- `blackout`, `block_udp`, `mtu`: pautan terputus, hanya menyekat UDP, dan lubang hitam MTU laluan.
- `codel_target`, `codel_interval`, `codel_ecn`: pengurusan baris gilir aktif CoDel.
- `tcp_rto`: masa menunggu penghantaran semula selepas segmen hilang pada pengangkut TCP yang boleh dipercayai.

`SimLinkStat` merumuskan bilangan bait/paket yang dihantar dan diterima bagi setiap arah, serta punca kehilangan paket seperti rawak, baris gilir, tong token, NAT, MTU, CoDel dan lubang hitam, bersama penanda ECN dan kiraan penghantaran semula TCP.

### `SimNat`

`SimNat` ialah gerbang keadaan sebenar yang menghala mengikut `NatType`: ia mengekalkan pemetaan bebas titik akhir untuk NAT kon, memperuntukkan port mengikut tupel destinasi untuk NAT simetri, dan melaksanakan penapisan masuk yang masing-masing bebas titik akhir, berkaitan alamat dan berkaitan port. `with_port_range` boleh mengecilkan atau meluaskan ruang port pemetaan untuk mencipta senario simetri tegar.

### Memacu sesi

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: memajukan penghantaran, penerimaan dan pemasa bagi sepasang sesi.
- `drive_flow_li(world, flow_li, step)`: memajukan beberapa kumpulan `SimFlow` secara serentak sambil berkongsi nod kekangan yang sama.
- `run_pair(world, future_a, future_b, max_sim_dur)`: membuat pertanyaan serentak kepada dua future dalam masa maya, sesuai untuk proses asinkron seperti penembusan.

### Penembusan dan geganti

`world.host(node_id)` mengembalikan `SimPunchHost` yang melaksanakan `mpath_punch::PunchHost`, membolehkan strategi penembusan sebenar dijalankan pada nod simulasi. `SimControlPair::new(world, ep_a, ep_b, one_way)` menjana sepasang saluran kawalan dengan kependaman perambatan, sambil melaksanakan `ControlChannel` dan `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` menambah pengepala `ChannelData` 4 bait pada mana-mana pautan untuk menggabungkan trafik geganti mengikut saluran; `RelayQueue::push_drop_oldest` dan `PushOutcome` menyediakan baris gilir berhad dan dasar pembuangan, manakala `ChannelDataHdr` mengendalikan pengekodan dan penyahkodan pengepala.

### Penangkapan paket dan penjejakan

`PcapWriter` boleh menulis dalam format libpcap untuk pemeriksaan menggunakan Wireshark; `SimPacketTrace` merekodkan nod, jenis paket, nombor urut dan panjang bagi setiap mesej yang telah dihantar, bagi menyemak perbelanjaan dan nisbah FEC.

### Crate berkaitan

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sesi sans-I/O yang diuji.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstraksi pautan dan penimbal.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definisi jenis NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Menjalankan strategi penembusan pada hos simulasi.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Pelaksanaan sesi yang sama pada masa larian sebenar.
