# ການປະສານງານການເຈາະຫຸກ NAT ທີ່ບໍ່ຂຶ້ນກັບ Runtime

`mpath-punch` ມີໜ້າທີ່ເຊື່ອມຕໍ່ສອງເສັ້ນທາງໃຫ້ສູບຊູບຊ້າງຫຼັງຈາກຜ່ານ NAT: ແລກປ່ຽນປະເພດ NAT ແລະ ທີ່ຢູ່ສັກຢົກຂອງທັງສອງຝ່າຍ, ເລືອກກົນລະຍຸດການເຊື່ອມຕໍ່ໂດຍກົງ, Cone, Symmetric ຫຼື Relay, ແລະ ເມື່ອການກວດພົບສຳເລັດແລ້ວຈະສົ່ງເສັ້ນທາງທີ່ສາມາດໃຊ້ໃນການສື່ສານໂດຍກົງໄດ້; ເມື່ອ UDP ບໍ່ສາມາດໃຊ້ງານໄດ້ ຍັງສາມາດປ່ຽນໄປໃຊ້ TCP ເພື່ອເປີດການເຊື່ອມຕໍ່ພ້ອມກັນໄດ້.

crate ເອງບໍ່ໄດ້ຈັດການກັບ socket ແລະ ນາຍະທີ, ການ I/O ທັງໝົດຜ່ານ `PunchHost` ແລະ ການສົ່ງສັນຍານທັງໝົດຜ່ານ `PunchSignal` ເພື່ອສັ່ງການ, ດັ່ງນັ້ນກົນລະຍຸດຊຸດດຽວກັນຈຶ່ງສາມາດເຮັດວຽກໄດ້ທັງໃນ `hio` ແທ້ຈິງຂອງ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ແລະ ໃນໂປຣແກຣມຈຳລອງແບບກຳນົດຜົນໄດ້ແນ່ນອນ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## ການໃຊ້ງານ ແລະ ອິນເຕີເຟດ

```rust
//! ຕົວຢ່າງສະແດງການເລືອກກົນລະຍຸດການເຈາະຫຸກອີງຕາມປະເພດ NAT ຂອງທັງສອງຝ່າຍ ແລະ ການກວດສອບແພັກເກັດກວດພົບການເຈາະຫຸກ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Cone NAT ທີ່ປຽບທຽບກັບ Symmetric NAT ທີ່ຄາດເດົາໄດ້ ໃຊ້ການຄາດເດົາພອດຝ່າຍ Symmetric
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ແພັກເກັດກວດພົບມີຂະໜາດຄົງທີ່ 32 ໄບ, ມີ magic ແລະ ການກວດສອບ CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // ຝ່າຍກົງກັນຂ້າມຈະຕອບກັບ Pong ໂດຍໃຊ້ nonce ຂອງຕົນເອງ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ເບິ່ງໂຄດສົມບູນໄດ້ທີ່ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### ການເລືອກກົນລະຍຸດ

`select_punch_method(local, remote)` ຈະປ່ຽນ `NatType` ຂອງທັງສອງຝ່າຍໃຫ້ເປັນ `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), ແລ້ວຈຶ່ງກວດຄົ້ນຕາຕະລາງການຕັດສິນໃຈເພື່ອໃຫ້ໄດ້ `PunchMethod`:

- `Direct`: ທັງສອງຝ່າຍຢູ່ເທິງເຄືອຂ່າຍສາທາລະນະ, ເຊື່ອມຕໍ່ໂດຍກົງ.
- `Cone`: ຝ່າຍໃດຝ່າຍໜຶ່ງເປັນ Open ຫຼື ທັງສອງຝ່າຍເປັນ Cone.
- `SymToCone`: ການປະສົມປະສານລະຫວ່າງ Cone ແລະ Symmetric.
- `BothEasySym`: ທັງສອງຝ່າຍເປັນ Symmetric NAT ທີ່ມີຂັ້ນຕອນການຄາດເດົາໄດ້.
- `TcpSimOpen`: ຜູ້ເອີ້ນໃຊ້ຈະເລືອກໃຊ້ `TcpPuncher` ເພີ່ມເຕີມເມື່ອເສັ້ນທາງ UDP ບໍ່ສາມາດໃຊ້ງານໄດ້, ຕາຕະລາງການຕັດສິນໃຈຈະບໍ່ສົ່ງຄືນຄ່ານີ້ກັບຄືນ.
- `RelayOnly`: ຝ່າຍໃດຝ່າຍໜຶ່ງບໍ່ຮູ້ປະເພດ ຫຼື ເປັນ Hard Symmetric, ສາມາດໃຊ້ໄດ້ແຕ່ Relay.

### `PunchProfile` ແລະ ທີ່ຢູ່ສັກຢົກ

`PunchProfile` ບັນຈຸ `nat`, ຂັ້ນຕອນການຄາດເດົາ `stride`, `nonce` ສຳລັບຕັດສິນຂໍ້ຂັດແຍ່ງ, ແລະ `Candidate` ສູງສຸດ `MAX_CANDIDATE_CNT` ຄ່າ. `Candidate` ປະກອບດ້ວຍ `LinkAddr`, ລະດັບຄວາມສຳຄັນ ແລະ ການລະບຸວ່າເປັນທີ່ຢູ່ແບບສະທ້ອນຫຼືບໍ່. ມີການ implement `Encode` / `Decode` ເພື່ອໃຫ້ສາມາດນຳໄປໃສ່ໃນ payload ຂອງຂໍ້ຄວາມຄວບຄຸມໄດ້ໂດຍກົງ.

### `PunchPacket`

ແພັກເກັດກວດພົບມີຂະໜາດຄົງທີ່ 32 ໄບ, ຫຼັງຈາກ magic ແລະ ເວີຊັນແລ້ວ ຈະຕາມດ້ວຍ `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ແລະ 4 ໄບສຸດທ້າຍເປັນ CRC32.

- `ping(session_token, sender_nonce, seq)` ສ້າງແພັກເກັດກວດພົບ.
- `pong(local_nonce)` ສ້າງການຕອບກັບ.
- `encode_to(buf)` ຂຽນຂໍ້ຄວາມລົງໃນ buf ແລະ ສົ່ງຄືນຄວາມຍາວ.
- `decode_verify(pkt)` ກວດສອບຄວາມຍາວ, magic, ເວີຊັນ ແລະ CRC32.

### `PunchCoordinator`

ຂັ້ນຕອນສົມບູນຂອງການປະສານງານການເຈາະຫຸກໜຶ່ງຄັ້ງ:

- `negotiate(signal, local, req_id)` ແລກປ່ຽນ `PunchProfile`, ກຳນົດ `GlareRole` ອີງຕາມຄ່າ nonce, ແລະ ສົ່ງຄືນ profile ຂອງຝ່າຍໄກ, ກົນລະຍຸດທີ່ເລືອກ ແລະ ບົດບາດ.
- `run_strategy(peer_key, role, ctx, strategy)` ດຳເນີນກົນລະຍຸດພາຍໃຕ້ການປ້ອງກັນຂອງການຫຼີກລ່ຽງ, ບັນຊີດຳ ແລະ ການລັອກກັນຂອງການເຈາະຫຸກແບບ Symmetric, ແລະ ສົ່ງຄືນ `Vec<PunchedPath>`.

`resolve_glare` ເປັນການຕັດສິນໃຈການເລີ່ມຕົ້ນພ້ອມກັນແບບກຳນົດຜົນໄດ້ແນ່ນອນ. `PunchBackoff` ຈະຫຼີກລ່ຽງການສົ່ງຄືນແບບ exponential ອີງຕາມຈຳນວນຄັ້ງທີ່ລົ້ມເຫຼວ, `PunchBlacklist` ຈະປິດກັ້ນຝ່າຍກົງກັນຂ້າມຊົ່ວຄາວຫຼັງຈາກລົ້ມເຫຼວຕໍ່ເນື່ອງ, ແລະ `SymPunchLock` ຮັບປະກັນວ່າໃນເວລາດຽວກັນຈະມີການດຳເນີນການເຈາະຫຸກແບບ Symmetric ທີ່ໃຊ້ຊັບພະຍາກອນສູງພຽງໜຶ່ງຢ່າງ.

### ກົນລະຍຸດທີ່ມີໃນຕົວ

- `ConePuncher`: ຫຼັງຈາກແລກປ່ຽນທີ່ຢູ່ສັກຢົກແລ້ວ ຈະສົ່ງແພັກເກັດກວດພົບໄປທັງສອງທິດ, ເໝາະສົມສຳລັບ Cone NAT.
- `SymPuncher`: `sym_to_cone()` ໃຊ້ສຳລັບ Cone ຕໍ່ກັບ Symmetric, `both_easy_sym()` ໃຊ້ສຳລັບທັງສອງຝ່າຍທີ່ເປັນ Symmetric ທີ່ຄາດເດົາໄດ້; ພາຍໃນຈະໃຊ້ `PortSpray` ເພື່ອສົ່ງແພັກເກັດໄປທົ່ວພອດທີ່ຄາດເດົາໄດ້.
- `TcpPuncher`: ໃຊ້ພອດທ້ອງຖິ່ນດຽວກັນເພື່ອເປີດ TCP ພ້ອມກັນ ແລະ ກວດສອບການເຊື່ອມຕໍ່.

ທັງໝົດນີ້ implement `PunchStrategy`, ມີ `method`, `signal_range`, `initiate` ແລະ `respond`, ເຊິ່ງ `PunchCoordinator` ເປັນຜູ້ເອີ້ນໃຊ້.

### `PunchHost` ແລະ `PunchSignal`

`PunchHost` ເຮັດໃຫ້ I/O ແລະ ນາຍະທີເປັນນາມມະທຳ: ການຈັດສັນ/ຄືນຄືນບັບເຟີ, ການ bind UDP, ການ bind ກຸ່ມພອດ, ການເປີດ TCP ພ້ອມກັນ, ການນອນ, ເວລາປັດຈຸບັນ, ທີ່ຢູ່ແບບສະທ້ອນ ແລະ ການຕັ້ງຄ່າ TTL. ການ implement ແທ້ຈິງມີຢູ່ໃນ `HioPunchHost` ແລະ `ObfsPunchHost` ຂອງ `mpath-hio`, ສ່ວນການ implement ແບບຈຳລອງມີຢູ່ໃນ `SimPunchHost`.

`PunchSignal` ຕ້ອງການພຽງການສົ່ງ ແລະ ຮັບ `ControlMsg`. `CtlPunchSignal` ສາມາດປັບໃຊ້ `mpath_ctl::ControlChannel` ໃດໆໃຫ້ເປັນຊ່ອງທາງສົ່ງສັນຍານໄດ້.

### crate ທີ່ກ່ຽວຂ້ອງ

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): ປະເພດ NAT ແລະ ຂັ້ນຕອນການຄາດເດົາ.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): ຂໍ້ຄວາມຄວບຄຸມ ແລະ ຊ່ອງທາງສົ່ງສັນຍານ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ການເຮັດໃຫ້ເສັ້ນທາງ ແລະ ທີ່ຢູ່ເປັນນາມມະທຳ.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ຫຼັກ socket ຈິງ.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：ຫຼັກຄວາມແນ່ນອນ ແລະ ການຈຳລອງ NAT.
