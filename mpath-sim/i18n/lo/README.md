# ໂຄງຂ່າຍແບບກຳນົດໄດ້ ແລະ ໂຕຈຳລອງ NAT

`mpath-sim` ໃຫ້ໂປຣໂຕຄອລ multipath ເຮັດວຽກໃນໜ່ວຍຄວາມຈຳເລີຍ: ໂມງຈິນຕະພາບຈະດັນເຫດການແບບຈຳແນກໄປຂ້າງໜ້າ, ເກດເວດ NAT 9 ສະຖານະຈະກຳນົດການຈັບຄູ່ (mapping) ແລະ ການກັ່ນຕອງ, ເຊື່ອມຈະບັງຄັບຄວາມລ່າຊ້າ, ການສູນເສຍແພັກເກັດ ແລະ ການຈຳກັດຄວາມໄວຕາມການຕັ້ງຄ່າ, ລະຫັດຊຸດດຽວກັນສາມາດປະເຊີນກັບສະຖານະການ WAN ລະດັບນາທີໃຫ້ສຳເລັດພາຍໃນພຽງມິນລິວິນາທີ ແລະ ຜົນລັບສາມາດເຮັດຊ້ຳໄດ້.

ມັນບໍ່ໄດ້ພັນທະກັບຫອນແກັບເຄືອຂ່າຍຈິງ ແລະ ກໍບໍ່ຂຶ້ນກັບ runtime ແບບ asynchronous, ຜ່ານ `SimWorld` ຈະເປີດໃຫ້ເຂົ້າເຖິງໂນດ, socket, ເຊື່ອມ ແລະ ເຮົາສາກ hole-punching, ເພື່ອໃຫ້ unit test ແລະ regression test ສາມາດຂັບເຄື່ອນໄດ້ໂດຍກົງ.

## ການໃຊ້ງານ ແລະ ໜ້າຈິ່ງ

```rust
//! ສະແດງຕົວຢ່າງການເຮັດ handshake ແລະ ສົ່ງ flow ໜຶ່ງຜ່ານໂຄງຂ່າຍຈິນຕະພາບແບບກຳນົດໄດ້.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ເມລັດ seed ທີ່ກຳນົດຄົງທີ່ ເຮັດໃຫ້ການສູນເສຍແພັກເກັດ, jitter ແລະ ເວລາສາມາດເຮັດຊ້ຳໄດ້ຢ່າງສົມບູນ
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

  // ຈັບ virtual socket ແລະ ຮັບ public IP ຂອງຝ່າຍ server
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ດັນ virtual time ໄປທຸກໆ 2 ms ຈົນກວ່າທັງສອງຝ່າຍຈະເຮັດ handshake ສຳເລັດ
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

  // ສົ່ງ flow ໜຶ່ງ ແລະ ອ່ານຢູ່ຝ່າຍກົງກັນຂ້າມ, ຈາກນັ້ນຈົບດ້ວຍ FIN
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
  println!("ເວລາຈິນຕະພາບ {:?} ໄດ້ຮັບ {} ໄບ", world.elapsed(), got.len());
  Ok(())
}
```

ເບິ່ງລະຫັດຄົບຖ້ວນໄດ້ທີ່ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` ສ້າງ handle ຂອງ world ທີ່ສາມາດ clone ໄດ້; ເມລັດ seed ແລະ ລຳດັບການດຳເນີນການດຽວກັນຈະໃຫ້ຜົນລັບດຽວກັນ.

- `add_node` / `add_node_with_nat`: ເພີ່ມໂນດ ແລະ ພຶດຕິກຳ NAT, ສົ່ງຄືນ node ID.
- `bind_socket` / `bind_socket_with_mtu`: ຈັບ virtual socket UDP ຫຼື TCP ເທິງໂນດ.
- `node_pub_addr`: ຮັບ public IP ຂອງໂນດຫຼັງຈາກ NAT mapping.
- `set_node_profile` / `set_socket_profile`: ແທນທີ່ພາລາມິເຕີຂອງເຊື່ອມ.
- `set_blackout` / `set_socket_blackout`: ຈຳລອງການຂັດຂວາງເຊື່ອມ.
- `rebind_nat`: ໃຫ້ໂນດປ່ຽນ public IP, ຄອບຄຸມສະຖານະການ roaming.
- `node_stat`: ອ່ານຕົວນັບສະສົມຂອງການສົ່ງ-ຮັບ, ການສູນເສຍແພັກເກັດ ແລະ ECN.
- `now` / `elapsed` / `advance_by` / `step`: ດັນ virtual time ໄປຂ້າງໜ້າ.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: ຈັບແພັກເກັດ ແລະ ຕິດຕາມ header ຂອງແພັກເກັດແຕ່ລະໂຕ.

### `LinkProfile`

ອະທິບາຍຄຸນລັກສະນະທາງກາຍະພາບ ແລະ ຂອງຜູ້ໃຫ້ບໍລິການຂອງເຊື່ອມທາງດຽວ; ຄ່າເລີ່ມຕົ້ນແມ່ນເຊື່ອມທີ່ສະອາດ 20 ms:

- `prop_delay`, `jitter`: ຄວາມລ່າຊ້າໃນການສົ່ງສັນຍານ ແລະ jitter ແບບເອກະພາບ.
- `bw_bps`, `queue_byte_cap`: ຄວາມໄວແຫຼ່ງຂາດຂອງ DropTail ແລະ ຂອບເຂດສູງສຸດຂອງ queue.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: token bucket ແບບດວັດຊັດດຽວ ຫຼື ສອງ, ສາມາດທຳລາຍແພັກເກັດ ຫຼື ໝາຍ ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: ການສູນເສຍແພັກເກັດແບບເອກະລາດ ແລະ Gilbert-Elliott burst loss.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: ການຈັດຜິດລຳດັບ ແລະ ຄວາມລ່າຊ້າສູງແບບ heavy-tail.
- `ack_compress_span`: ລວບລວມ ACK ຂະໜາດນ້ອຍ.
- `blackout`, `block_udp`, `mtu`: ເຊື່ອມຂັດ, ປິດກັ້ນແຕ່ UDP, ແລະ path MTU black hole.
- `codel_target`, `codel_interval`, `codel_ecn`: ການຈັດການຄิวແບບເຊิงກິດຈະ CoDel.
- `tcp_rto`: ເວລາລໍຖ້າສົ່ງຄືນຫຼັງຈາກ TCP ສູນເສຍ segment.

`SimLinkStat` ສະຫຼຸບຈຳນວນໄບ/ແພັກເກັດທີ່ສົ່ງ-ຮັບໃນແຕ່ລະທິດ, ພ້ອມທັງສາເຫດການສູນເສຍແພັກເກັດຈາກ random, queue, token bucket, NAT, MTU, CoDel, black hole ແລະ ອື່ນໆ, ລວມທັງ ECN marking ແລະ TCP retransmission count.

### `SimNat`

`SimNat` ແມ່ນເກດເວດທີ່ມີສະຖານະຈິງ ແລະ ສົ່ງຕໍ່ຕາມ `NatType`: ສຳລັບ cone NAT ຈະຮັກສາ endpoint-independent mapping, ສຳລັບ symmetric NAT ຈະຈັດສັນ port ຕາມ destination tuple, ແລະ ປະຕິບັດ inbound filtering ແບບ endpoint-independent, address-dependent ແລະ port-dependent ເປັນແຕ່ລະແບບ. `with_port_range` ສາມາດຫຼຸດ ຫຼື ຂະຫຍາຍ port mapping space ເພື່ອສ້າງສະຖານະການ hard symmetric.

### ການຂັບເຄື່ອນ session

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ດັນການສົ່ງ-ຮັບ ແລະ timer ຂອງຄູ່ session.
- `drive_flow_li(world, flow_li, step)`: ດັນ `SimFlow` ຫຼາຍຊຸດພ້ອມກັນ, ແບ່ງປັນ bottleneck node ດຽວກັນ.
- `run_pair(world, future_a, future_b, max_sim_dur)`: ສອບຖາມ future ສອງໂຕພ້ອມກັນໃນ virtual time, ເໝາະສຳລັບຂະບວນການ asynchronous ເຊັ່ນ hole punching.

### Hole punching ແລະ relay

`world.host(node_id)` ສົ່ງຄືນ `SimPunchHost`, ປະຕິບັດ `mpath_punch::PunchHost`, ໃຫ້ນະໂຍບາຍ hole punching ຈິງເຮັດວຽກເທິງ simulated node. `SimControlPair::new(world, ep_a, ep_b, one_way)` ສ້າງຄູ່ control channel ທີ່ມີ propagation delay, ພ້ອມທັງປະຕິບັດ `ControlChannel` ແລະ `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ເພີ່ມ header `ChannelData` 4 ໄບເທິງເຊື່ອມໃດໆ, ໃຊ້ channel ເພື່ອ multiplex relay traffic; `RelayQueue::push_drop_oldest` ແລະ `PushOutcome` ໃຫ້ bounded queue ແລະ ນະໂຍບາຍການທຳລາຍ, ສ່ວນ `ChannelDataHdr` ຮັບຜິດຊອບ header encoding/decoding.

### ຈັບແພັກເກັດ ແລະ trace

`PcapWriter` ສາມາດຂຽນອອກໃນຮູບແບບ libpcap ເພື່ອໃຫ້ກວດກາດ້ວຍ Wireshark ໄດ້; `SimPacketTrace` ບັນທຶກ node, ປະເພດແພັກເກັດ, sequence number ແລະ ຄວາມຍາວຂອງແຕ່ລະແພັກເກັດທີ່ສົ່ງໄປແລ້ວ, ເພື່ອກວດສອບ overhead ແລະ FEC ratio.

### crate ທີ່ກ່ຽວຂ້ອງ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：ການເຊື່ອມຕໍ່ sans-I/O ທີ່ຖືກທົດສອບ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ການຫຼອມລວມຂອງເສັ້ນທາງ ແລະ ບັບເຟີ.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：ການກຳນົດປະເພດ NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：ດຳເນີນນະໂຍບາຍການເຈາະຜ່ານໃນເຄື່ອງແມ່ບ້ານທີ່ຈຳລອງ.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ການນຳໃຊ້ການເຊື່ອມຕໍ່ດຽວກັນໃນການດຳເນີນງານແທ້.
