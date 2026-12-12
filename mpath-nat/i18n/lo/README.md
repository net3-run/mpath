# ການຈັດປະເພດພຶດຕິກຳ NAT ແລະ ການເອັນໂຄດ/ດີໂຄດ STUN

`mpath-nat` ແມ່ນຫ້ອງປຸກກຳນົດ NAT ແບບບໍ່ມີ I/O: ຈັດລຽງທີ່ຢູ່ mapping ຈາກການກວດຫາ STUN ໃຫ້ເປັນ 9 ປະເພດພຶດຕິກຳ NAT, ແລະ ອີງໃສ່ຄ່າເລື່ອນພອດເພື່ອກຳນົດວ່າ NAT ແບບສົມມາດຄາດເດົາໄດ້ຫຼືບໍ່, ສາມາດເຮັດ hole-punching ໂດຍກົງໄດ້ຫຼືບໍ່.

crate ໜ່ວຍດຽວກັນນີ້ຍັງມີການເອັນໂຄດ/ດີໂຄດແພັກເກັດ Binding ຂອງ STUN ຕາມ RFC 5389, ການວິເຄາະແພັກເກັດການແຈກຈ່າຍພອດຂອງ NAT-PMP ແລະ PCP, ພ້ອມທັງ EWMA ແລະ ການຄຳນວນຄວາມຊັກຊ້າແບບ hedge ສຳລັບການກວດຫາແບບພ້ອມກັນ.

## ການນຳໃຊ້ ແລະ ອິນເຕີເຟດ

```rust
//! ຕົວຢ່າງການເອັນໂຄດ/ດີໂຄດແພັກເກັດ Binding ຂອງ STUN ແລະ ການຈັດປະເພດພຶດຕິກຳ NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // ເອັນໂຄດຄຳຮ້ອງຂໍ ແລ້ວອ່ານຄືນ, ກວດສອບວ່າ FINGERPRINT ແລະ ຟີລດ໌ກົງກັນ
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // ສ້າງການຕອບກັບທີ່ມີທີ່ຢູ່ mapping ແລ້ວດີໂຄດ
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // ກຳນົດພຶດຕິກຳ NAT ຈາກຜົນສັງເກດ: mapping ບໍ່ປ່ຽນ ແລະ ບໍ່ໄດ້ຮັບການຕອບກັບທີ່ປ່ຽນ IP/ພອດ
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

ເບິ່ງໂຄດເຕັມໄດ້ທີ່ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

enum 9 ຄ່າ, ສອດຄ່ອງກັບ RFC 5780 ແລະ NAT ແບບສົມມາດທີ່ມີຂັ້ນຕອນຄາດເດົາໄດ້:

- `OpenInternet`: ທີ່ຢູ່ IP ສາທາລະນະຂອງເຄື່ອງກົງກັບທີ່ຢູ່ mapping.
- `NoPat`: ໃຊ້ IP ສາທາລະນະ ແຕ່ພອດຖືກແປງແບບ 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT ແບບ cone ທີ່ mapping ບໍ່ຂຶ້ນກັບຈຸດປາຍ, ຕ່າງກັນຢູ່ທີ່ເງື່ອນໄຂການກັ່ນຕອງແພັກເກັດເຂົ້າ.
- `Symmetric`: ພອດ mapping ປ່ຽນແປງຕາມທີ່ຢູ່ຈຸດປາຍ, ຄ່າເລື່ອນບໍ່ສາມາດຄາດເດົາໄດ້.
- `SymUdpFirewall`: ອະນຸຍາດແຕ່ຈຸດປາຍທີ່ມີບັນທຶກການສົ່ງອອກໄປກ່ອນໜ້ານີ້ເທົ່ານັ້ນ, ທີ່ຢູ່ mapping ເອງບໍ່ປ່ຽນແປງຕາມຈຸດປາຍ.
- `SymmetricEasyInc`, `SymmetricEasyDec`: ພອດເພີ່ມຂຶ້ນຕາມຂັ້ນຕອນບວກ/ລົບທີ່ຄົງທີ່, ຄາດເດົາໄດ້ ແລະ ໃຊ້ສຳລັບ port scanning.

ຟັງຊັນຊ່ວຍກຳນົດ: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. ການເຊີຍຣຽລໄຊ໌ໃຊ້ `as_u8` / `from_u8`, ປະຕິບັດ `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` ຮັບຜົນສັງເກດດິບທັງໝົດຈາກການກວດຫາໜຶ່ງຄັ້ງ:

- `local_addr`: ທີ່ຢູ່ທີ່ຜູກພັນຂອງເຄື່ອງ.
- `mapped_primary`: ທີ່ຢູ່ພາຍນອກທີ່ຈຸດປາຍ STUN ເຫຼັກຫຼັກລາຍງານ.
- `mapped_other`: ທີ່ຢູ່ mapping ຈາກການຂໍຈຸດປາຍ STUN ເຫຼັກທີສອງ ໂດຍໃຊ້ socket ດຽວກັນ.
- `mapped_stun_li`: ທີ່ຢູ່ STUN ທີ່ແຍກຈາກກັນຫຼາຍແຫ່ງທີ່ບັນທຶກຕາມລຳດັບການສອບຖາມ.
- `recv_change_ip_port`, `recv_change_port`: ວ່າແພັກເກັດຕອບກັບທີ່ປ່ຽນ IP/ປ່ຽນພອດຕາມ RFC 5780 ໄດ້ມາຮອດຫຼືບໍ່.
- `port_sample_li`: ພອດ mapping ຈາກການຜູກພັນຕາມລຳດັບຫຼາຍຄັ້ງ, ໃຊ້ສຳລັບການອະນຸມານຂັ້ນຕອນ.

`NatClassifier::classify(&input)` ສົ່ງຄືນ `NatReport { nat, mapped, stride }`. `stride` ແມ່ນຂັ້ນຕອນຂອງພອດທີ່ອະນຸມານໄດ້, ຖ້າບໍ່ສາມາດອະນຸມານໄດ້ຈະເປັນ 0.

### ແພັກເກັດ STUN

`StunReq` ແທນ Binding Request, ມີຟີລດ໌ 12 ໄບຕ໌ຄື `tx_id`, `change_ip`, `change_port` ແລະ `add_fingerprint`. `encode_to(&mut buf)` ຂຽນລົງໃນແພັກເກັດ ແລະ ສົ່ງຄືນຄວາມຍາວ, `decode_from(pkt)` ກວດສອບ magic cookie ແລະ FINGERPRINT. `StunResp` ມີຈຸດປາຍທີ່ເປັນໄປໄດ້ສອງແຫ່ງຄື `mapped` ແລະ `other`, ອິນເຕີເຟດການເອັນໂຄດ/ດີໂຄດດຽວກັນ.

### ການແຈກຈ່າຍພອດ

- `MapRequest` + `MapProtocol`: `encode_natpmp` ສ້າງຄຳຮ້ອງຂໍ NAT-PMP, `encode_pcp` ສ້າງຄຳຮ້ອງຂໍ PCP.
- `decode_natpmp_map` / `decode_pcp_map`: ວິເຄາະການຕອບກັບ ເພື່ອໄດ້ `MapLease` ຫຼື `PcpMapResponse`.
- `renew_after_sec`: ກຳນົດເວລາຕໍ່ອາຍຸໃໝ່ຕາມໄລຍະເວລາໃຫ້ເຊົ້າ.

### ການປະເມີນຄວາມຊັກຊ້າ

`EwmaRtt` ໃຊ້ `record_ok(rtt_us)` ເພື່อลວມຕົວຢ່າງທີ່ສຳເລັດ (alpha ເທົ່າກັບ 1/4), `record_fail(now_ns)` ເພື່ອເພີ່ມຄ່າຜ່ອນຜັນແບບ exponential backoff ແລະ ເຂົ້າສູ່ໄລຍະພັກ, `in_cooldown` ເພື່ອກວດວ່າຍັງຢູ່ໃນໄລຍະພັກຫຼືບໍ່.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ເອົາ p75 ຂອງ RTT ຄູນ 1.5, ຈຳກັດໃຫ້ຢູ່ໃນຊ່ວງທີ່ກຳນົດ ເພື່ອໃຊ້ເປັນຄວາມຊັກຊ້າແບບ hedge ສຳລັບຄຳຮ້ອງຂໍພ້ອມກັນ; ຖ້າບໍ່ມີຕົວຢ່າງຈະສົ່ງຄືນ `fallback`.

### crate ທີ່ກ່ຽວຂ້ອງ

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ການອ່ານ/ຂຽນຂໍ້ມູນແບບ binary ແລະ `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ໃຊ້ຜົນການຈັດປະເພດເພື່ອເລືອກຍຸດທະສາດ hole-punching.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): ຈຳລອງ gateway NAT 9 ສະຖານະ.
