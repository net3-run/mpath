# ໂປຣໂຕຄອນການຂົນສົ່ງແບບຫຼາຍເສັ້ນທາງທີ່ໜ້າເຊື່ອຖື

`MpSession` ເປັນສະເຕດແມຊີນສຳລັບການຂົນສົ່ງແບບຫຼາຍເສັ້ນທາງທີ່ໜ້າເຊື່ອຖືໂດຍບໍ່ມີ I/O: ຜູ້ເອີ້ນໃຊ້ສົ່ງດາຕາແກຣມທີ່ໄດ້ຮັບພ້ອມກັບ `Instant` ເຂົ້າໄປ ແລ້ວດຶງດາຕາແກຣມທີ່ລໍສົ່ງອອກມາ. ການຈັບມື, ພື້ນທີ່ເລກແພັກເກັດແຍກອິດສະຫຼະສຳລັບແຕ່ລະເສັ້ນທາງ, ການສົ່ງຊ້ຳແບບເລືອກຂ້າມເສັ້ນທາງ, ການຈັດຕາຕະລາງສະຕຣີມ ແລະການຄວບຄຸມຄວາມແອອັດລ້ວນເຮັດພາຍໃນສະເຕດແມຊີນ.

ພາຍໃນເຊສຊັນດຽວກັນ ສາມາດເລືອກຊ່ອງທາງສົ່ງ `Control` / `Highspeed` / `Smooth` ຕາມສະຕຣີມ ແລະແຕ່ລະເສັ້ນທາງຮັກສາຊ່ອງທາງຄວບຄຸມຄວາມແອອັດສອງຊ່ອງ ຄື ແບບຄວາມໄວສູງ ແລະແບບລື່ນໄຫຼ; ເສັ້ນທາງສາມາດເພີ່ມ, ເອົາອອກຈາກການໃຊ້ງານ, ຮັບຊ່ວງແທນຢູ່ບ່ອນເດີມ ແລະຜູກມັດໃໝ່ໄດ້ ເພື່ອໃຊ້ກັບຫຼາຍກາດເຄືອຂ່າຍ, ການໂຣມມິ້ງ ແລະການສະຫຼັບໄປໃຊ້ລະບົບສຳຮອງເມື່ອຂັດຂ້ອງ.

ແກນຫຼັກບໍ່ຂຶ້ນກັບຣັນໄທມ໌ແບບອະຊິງໂຄຣນັສ. ຮູບແບບຂໍ້ມູນໃນສາຍນຳໃຊ້ຊ້ຳ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), ອັລກອຣິທຶມຄວບຄຸມຄວາມແອອັດນຳໃຊ້ຊ້ຳ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), ສ່ວນໄດຣເວີແບບອະຊິງໂຄຣນັສ ເບິ່ງໄດ້ທີ່ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ແລະ [hio](https://atomgit.com/net3/hio).

## ປະສິດທິພາບ

${ ./bench/overview.md }

## ການໃຊ້ງານແລະອິນເຕີເຟຊ

```rust
//! ສະແດງການສ້າງຄູ່ປາຍທາງ `MpSession` ສອງຕົວທີ່ບໍ່ຕ້ອງໃຊ້ຣັນໄທມ໌ ເທິງຄິວລູບແບັກໃນຫນ່ວຍຄວາມຈຳ ແລະແລກປ່ຽນຂໍ້ມູນກັນ.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ດຶງດາຕາແກຣມທີ່ລໍສົ່ງຂອງຮອບນີ້ອອກມາ ແລ້ວສົ່ງໃຫ້ຄູ່ປາຍທາງທີລະແພັກເກັດ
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

  // ຝັ່ງເຊີບເວີກຳນົດພອດທ້ອງຖິ່ນໄວ້ລ່ວງໜ້າ ສ່ວນໄຄລເອັນເພີ່ມເສັ້ນທາງໄປຫາເຊີບເວີດ້ວຍຕົນເອງ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ຈັບມືໄປມາຈົນກວ່າທັງສອງຝັ່ງເຂົ້າສູ່ Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ເປີດສະຕຣີມຄວາມໄວສູງແບບມີລຳດັບ ຂຽນຂໍ້ມູນແລ້ວສິ້ນສຸດ
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // ຂັບເຄື່ອນໃຫ້ຄູ່ປາຍທາງປະກອບຂໍ້ມູນຄືນ ແລ້ວດຶງຊຸດຂໍ້ມູນທີ່ສົມບູນອອກມາ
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

`new(role, cfg, local_port_li, now)` ສ້າງເຊສຊັນ; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ໃຊ້ສອບຖາມສະຖານະການເຊື່ອມຕໍ່.

ທາງເຂົ້າຂໍ້ມູນແມ່ນ `on_datagram(path_id, &[u8], now)` ແລະ `on_datagram_bytes(path_id, Bytes, now)` ແບບ zero-copy ໂດຍຄ່າທີ່ສົ່ງຄືນແມ່ນຈຳນວນໄບຕ໌ທີ່ຖືກນຳໃຊ້. ທາງອອກຂໍ້ມູນແມ່ນ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ຫຼືໃຊ້ `poll_transmit_into` ຂອງ `TxSink` ເພື່ອຂຽນລົງໃນບັບເຟີພູລຂອງຜູ້ເອີ້ນໃຊ້ໃນບ່ອນເດີມ. `next_timer(now)` ສົ່ງຄືນເວລາຖັດໄປທີ່ຕ້ອງຂັບເຄື່ອນ.

ອິນເຕີເຟຊສະຕຣີມ: `open_stream(class, ordered)` ສ້າງສະຕຣີມ, `queue_send` / `queue_send_or_return` ຂຽນຂໍ້ມູນ, `finish_stream` ສິ້ນສຸດການສົ່ງ, `poll_chunk` ດຶງ `Chunk { stream, data, fin }` ອອກມາ, `set_stream_class` ສາມາດສະຫຼັບຊ່ອງທາງຂອງສະຕຣີມທີ່ກຳລັງໃຊ້ງານຢູ່ໃນບ່ອນເດີມໄດ້.

ດາຕາແກຣມແບບບໍ່ໜ້າເຊື່ອຖືລະດັບເຊສຊັນຖືກຈັດການໂດຍ `max_datagram_payload`, `queue_datagram` ແລະ `poll_datagram`.

### ການຈັດການເສັ້ນທາງ

`add_path` / `add_path_with_caps` / `add_path_with_meta` ເພີ່ມເສັ້ນທາງແລະສົ່ງຄືນເລກປະຈຳເສັ້ນທາງ. `add_path_with_meta` ເລືອກ MTU ເລີ່ມຕົ້ນແລະຂີດຈຳກັດເທິງຂອງການສຳຫຼວດຕາມຕະກູນທີ່ຢູ່: IPv4 ເລີ່ມທີ່ 1340 ໄບຕ໌ ໂດຍມີຂີດຈຳກັດ 1472, IPv6 ເລີ່ມທີ່ 1200 ໄບຕ໌ ໂດຍມີຂີດຈຳກັດ 1452, ສ່ວນຄຳແນະນຳ jumbo frame ສາມາດສູງເຖິງ 8972. ເມື່ອມີ `MAY_FRAGMENT` ຈະຂ້າມການສຳຫຼວດຄ່າທີ່ສູງຂຶ້ນ; ເມື່ອຮອງຮັບການບໍ່ແບ່ງສ່ວນ, `on_path_emsgsize` ຈະຫຼຸດຂອບເຂດເທິງໃຫ້ແຄບລົງດ້ວຍ zero RTT ແລ້ວສຳຫຼວດຄ່າທີ່ສູງຂຶ້ນຕາມຂັ້ນຕອນແບບຊ່ວງຄົງທີ່ແລະຂະໜາດກ້າວແບບຢຸດກ່ອນ. ເມື່ອແພັກເກັດນ້ອຍເຮັດວຽກປົກກະຕິແຕ່ແພັກເກັດໃຫຍ່ສູນຫາຍຕິດຕໍ່ກັນ ຈະຕັດສິນວ່າເປັນຫຼຸມດຳ, ຫຼຸດກັບມາທີ່ 1200 ແລ້ວສຳຫຼວດໃໝ່ໂດຍຖອຍເວລາຕາມ 3, 8, 15 ແລະ 30 ວິນາທີ.

- `add_path_at` ໃຊ້ລິ້ງໃໝ່ຮັບຊ່ວງຊ່ອງທີ່ຖືກເອົາອອກຈາກການໃຊ້ງານຢູ່ບ່ອນເດີມ ໂດຍຮັກສາສະຖານະເລກແພັກເກັດຂອງລິ້ງໄວ້.
- `retire_path` / `retire_stale_path` ເອົາເສັ້ນທາງທີ່ລະບຸ ຫຼືເສັ້ນທາງທີ່ບໍ່ຕອບສະໜອງເປັນເວລາດົນອອກຈາກການໃຊ້ງານ, `free_path_slot_cnt` ສອບຖາມຊ່ອງທີ່ສາມາດກູ້ຄືນມາໃຊ້ໃໝ່ໄດ້.
- `rebind_path` ຜູກມັດຄູ່ປາຍທາງຄືນໃໝ່ຫຼັງຈາກທີ່ຢູ່ປ່ຽນແປງ, `find_rebind_path` ຊອກຫາເສັ້ນທາງທີ່ສາມາດຜູກມັດໃໝ່ໄດ້.
- `on_path_lost` ໝາຍເສັ້ນທາງວ່າສູນຫາຍ, `drain_path` ປິດຫຼັງຈາກລະບາຍແພັກເກັດທີ່ຢູ່ລະຫວ່າງການສົ່ງອອກໝົດແລ້ວ.
- `register_peer_addr` / `is_known_peer` ຮັກສາທີ່ຢູ່ຄູ່ປາຍທາງທີ່ຍອມຮັບໄດ້, `observed_addr` / `announce_observed_addr` ຈັດການທີ່ຢູ່ທີ່ສັງເກດເຫັນໂດຍ NAT.

### ສະຕຣີມ, ຄວາມແອອັດ ແລະດາຕາແກຣມ

`StreamClass` ແບ່ງເປັນ `Control` (ສັນຍານແລະໄດເຣັກທໍຣີ), `Highspeed` (ການໂອນຂໍ້ມູນຈຳນວນຫຼາຍໃນໂຟກຣາວ) ແລະ `Smooth` (ວຽກເບື້ອງຫຼັງແລະຄວາມໜ່ວງຕ່ຳ); ລຳດັບການຈັດຕາຕະລາງແມ່ນ `Control > Highspeed > Smooth`, ໂດຍ `Smooth` ມີຂີດຕ່ຳສຸດສຳຮອງໄວ້ເພື່ອປ້ອງກັນການຂາດຊັບພະຍາກອນ. `set_congestion_mode(mode, now)` ສະຫຼັບໂໝດ `mpath-cc` ສຳລັບເສັ້ນທາງທີ່ບໍ່ໜ້າເຊື່ອຖືທັງໝົດ.

`PathState` ປະກອບມີ `Probe`, `Active`, `Standby`, `Draining`, `Closed`, ໂດຍ `is_live` ໃຊ້ກວດສອບວ່າຍັງສາມາດຮອງຮັບການຈະລາຈອນໄດ້ຫຼືບໍ່. `CloseReason` ແຍກແຍະການປິດຕາມປົກກະຕິ, ການໝົດເວລາ, ຄວາມຍຸ່ງ, ຂໍ້ຜິດພາດຂອງໂປຣໂຕຄອນ, ການປະຕິເສດ, ເວີຊັນບໍ່ກົງກັນ ແລະເຊສຊັນບໍ່ກົງກັນ ເປັນຕົ້ນ.

### ການສັງເກດການ

`stats()` ສົ່ງຄືນ `SessionStats` ຊຶ່ງປະກອບມີສະຖານະ, ເລກເຊສຊັນ, ຈຳນວນເສັ້ນທາງ, ຈຳນວນເສັ້ນທາງທີ່ໃຊ້ງານຢູ່, ວິນໂດແລະຈຳນວນໄບຕ໌ທີ່ຢູ່ລະຫວ່າງການສົ່ງ, ອັດຕາການສົ່ງມອບຂໍ້ມູນແລະອັດຕາ pacing, `srtt` ຕ່ຳສຸດ, ຄວາມໜ່ວງສູງສຸດໃນຄິວ, ອັດຕາການສູນເສຍແພັກເກັດທີ່ຮ້າຍແຮງທີ່ສຸດ, ຈຳນວນແພັກເກັດທີ່ສົ່ງຊ້ຳ, ບັບເຟີຮັບ ແລະຄິວສົ່ງ.

`path_stat_into(&mut Vec<PathStat>)` ຕື່ມຂໍ້ມູນສະແຣັບຊັອດແຍກຕາມເສັ້ນທາງ ໂດຍມີຟິວ `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ໃຫ້ການສອບຖາມແຕ່ລະລາຍການ.

### ຮູບແບບຂໍ້ມູນໃນສາຍແລະ FEC

ໂມດູນ `wire` ສົ່ງອອກສ່ວນຫົວແພັກເກັດ 11 ໄບຕ໌, ເຟຣມທີ່ປະກອບກັນໄດ້, ປະເພດຕ່າງໆເຊັ່ນ `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ແລະ `PacketKind` ຊຶ່ງສາມາດສ້າງຫຼືກວດສອບແພັກເກັດໄດ້ໂດຍບໍ່ຕ້ອງພຶ່ງພາເຊສຊັນ.

ໂມດູນ `fec` ສົ່ງອອກ `FecEncoder`, `FecDecoder` ແລະ `FecParityFrame`, ໃຫ້ການແກ້ໄຂຄວາມຜິດພາດລ່ວງໜ້າແບບຈັດກຸ່ມນອກເຊສຊັນ; `fec_group_len` ແລະ `fec_parity_cnt` ຂອງ `MpConfig` ຄວບຄຸມອັດຕາສ່ວນເລີ່ມຕົ້ນພາຍໃນເຊສຊັນ.

### ການຕັ້ງຄ່າ

| ຟິວ                                | ຄ່າເລີ່ມຕົ້ນ   | ຄວາມໝາຍ                                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU ເລີ່ມຕົ້ນແລະຂີດຈຳກັດ                                 |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | ວິນໂດຂອງເຊສຊັນ                                           |
| `path_max`                         | 32             | ຈຳນວນເສັ້ນທາງສູງສຸດ                                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ຄວາມໜ່ວງແລະການຢືນຢັນແບບຫຼຸດຄວາມຖີ່                       |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ການຮັກສາການເຊື່ອມຕໍ່ແລະເວລາໝົດອາຍຸເມື່ອບໍ່ມີການເຄື່ອນໄຫວ |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | ການແບ່ງກຸ່ມ FEC ແລະຈຳນວນແພັກເກັດພາຣິຕີ                   |
| `cc`                               | ເລີ່ມຕົ້ນ      | ການຕັ້ງຄ່າການຄວບຄຸມຄວາມແອອັດຂອງເສັ້ນທາງ                  |

## ລາຍລະອຽດການປະເມີນປະສິດທິພາບ

${ ./bench/detail.md }
