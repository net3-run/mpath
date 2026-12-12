# ການເຊື່ອມຕໍ່ແພັກເກັດຂໍ້ມູນທີ່ບໍ່ມີເວລາເຮັດວຽກ

ກຳນົດໂມເດລການເຊື່ອມຕໍ່ສຳລັບຊັ້ນການສົ່ງອອກທີ່ແຍກອອກຈາກການຈັດຕັ້ງໂຊເຄັດ: `LinkAddr` / `LinkMeta` ອະທິບາຍທີ່ຢູ່, MTU ແລະ ຄວາມສາມາດ, ສ່ວນ `AsyncLink` / `OwnedBuf` ອະທິບາຍການສົ່ງ-ຮັບແບບອະຊິງໂຣນທີ່ຄືນຄວາມເປັນເຈົ້າຂອງ.

ເຄື່ອງຈັກຫຼາຍເສັ້ນທາງເລືອກການເຊື່ອມຕໍ່ຕາມ `LinkAddr`, ຕັດສິນໃຈເລື່ອງການປະມວນຜົນເປັນກຸ່ມ, GSO, ECN ແລະ ການກວດຫາ MTU ຕາມ `LinkCaps`, ໂດຍບໍ່ຈຳເປັນຕ້ອງຮູ້ວ່າຊັ້ນລຸ່ມແມ່ນ UDP, TCP, ເຣເລ ຫຼື ວົງຈອນຄືນໃນໜ່ວຍຄວາມຈຳ.

ຮູບແບບເສັ້ນສາຍຖືກຈັດຕັ້ງໂດຍ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); ແຜ່ນຂັບເຄື່ອນແບບອະຊິງໂຣນສາມາດເຊື່ອມຕໍ່ກັບ [hio](https://atomgit.com/net3/hio).

## ການນຳໃຊ້ ແລະ ສ່ວນຕໍ່ລາກ

```rust
//! ສະແດງຕົວຢ່າງການສ້າງ ແລະ ການເຂົ້າ-ອອກລະຫັດໄປ-ມາ `LinkAddr` ແລະ `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // ຫຼັງຈາກເຂົ້າລະຫັດແລ້ວ, ການອອກລະຫັດຈາກບັບເຟີດຽວກັນຄວນເຮັດໃຫ້ທີ່ຢູ່ຖືກຄືນຄືເກົ່າທັງໝົດ
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ເມື່ອຜູກການເຊື່ອມຕໍ່, ໃຫ້ຕື່ມຂໍ້ມູນເມຕາແບບສະຖຽນພຽງຄັ້ງດຽວ
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` ແລະ `LinkMeta`

`LinkAddr` ໃຊ້ໂຄງສ້າງເປັນເອກະພາບເພື່ອສະແດງທີ່ຢູ່ການເຊື່ອມຕໍ່ປະເພດຕ່າງໆ: `kind`, `port_hint`, `ip` ຂະໜາດ 16 ໄບ (IPv4 ຈະຖືກເກັບເປັນ `::ffff:a.b.c.d`) ແລະ `scope_id`, ການເຂົ້າລະຫັດຂະໜາດຄົງທີ່ແມ່ນ `ADDR_WIRE_LEN` ໄບ.

`unspec(kind)` ສ້າງທີ່ຢູ່ຕົວແທນ; `loopback_v4(port)` ສ້າງທີ່ຢູ່ການເຊື່ອມຕໍ່ວົງຈອນຄືນ IPv4 `127.0.0.1` ສຳລັບໃຊ້ໃນການທົດສອບ ແລະ ການວັດແທກພື້ນຖານວົງຈອນຄືນ; `from_socket_addr` / `from_tcp_addr` ສ້າງຈາກ `SocketAddr`; `to_socket_addr` ຈະສົ່ງຄືນຜົນສະເພາະທີ່ຢູ່ UDP/TCP ເທົ່ານັ້ນ; `is_v4_mapped` ກວດສອບບັງກັບ IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ກວດສອບວ່າທີ່ຢູ່ສາມາດສົ່ງໄດ້ທົ່ວໂລກຫຼືບໍ່, ໂດຍຍົກເວັ້ນຂະແໜງສ່ວນຕົວ, CGNAT, Fake-IP, ວົງຈອນຄືນ, ທີ່ຢູ່ລະດັບເຊື່ອມຕໍ່ ແລະ ທີ່ຢູ່ໃນເອກະສານ; `mpath-pubip` ແລະ `mpath-doh` ກໍນຳໃຊ້ການກວດສອບນີ້ຊ້ຳ.

`LinkMeta` ແມ່ນຂໍ້ມູນອະທິບາຍທີ່ບໍ່ປ່ຽນແປງຫຼັງຈາກຜູກແລ້ວ: ໝາຍເລກການເຊື່ອມຕໍ່ `id`, ປະເພດ `kind`, ຄວາມສາມາດ `caps`, ຂະໜາດສູງສຸດຕໍ່ແພັກເກັດ `mtu`, ຈຳນວນສ່ວນຍ່ອຍສູງສຸດຂອງ GSO `gso_max_seg` ແລະ ທີ່ຢູ່ສ່ວນຕົວ `local`.

### ການເຂົ້າ-ອອກລະຫັດ IP ແບບເລືອກໄດ້

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ໃຊ້ເຄື່ອງໝາຍຊະນິດຂະໜາດ 1 ໄບ (`0` / `4` / `6`) ບວກກັບການເຂົ້າລະຫັດທີ່ຢູ່ 4/16 ໄບ ເພື່ອເຂົ້າລະຫັດຈຸດປາຍທາງ IPv4/IPv6 ແບບເລືອກໄດ້, ໃຫ້ `bbb` ແລະ `msync` ນຳໃຊ້ຊ້ຳໃນຂໍ້ຄວາມດ້ານການຄວບຄຸມ.

### `LinkKind` ແລະ `LinkCaps`

`LinkKind` ກວມເອົາ `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ແລະ `Custom`; `is_udp` / `is_tcp` / `is_socket` ໃຊ້ສຳລັບແຍກສາຂາ.

`LinkCaps` ແມ່ນບິດຄວາມສາມາດຂະໜາດ `u16`:

- `BATCH_SEND` / `BATCH_RECV`: ການສົ່ງ-ຮັບເປັນກຸ່ມ.
- `GSO` / `GRO`: ການຫຼຸດຜ່ອນໜ້າທີ່ການແບ່ງສ່ວນຕອນສົ່ງ ແລະ ການລວມກຸ່ມຕອນຮັບ.
- `ECN`: ສາມາດອ່ານ-ຂຽນເຄື່ອງໝາຍ ECN ໄດ້.
- `IPV6`: ການເຊື່ອມຕໍ່ IPv6.
- `LOCAL_ONLY`: ໃຊ້ໄດ້ສະເພາະໃນເຄື່ອງນີ້ເທົ່ານັ້ນ.
- `RELIABLE_STREAM`: ສື່ສາຍສົ່ງແບບລຳດັບທີ່ໜ້າເຊື່ອຖື, ຂ້າມການສົ່ງຄືນໃໝ່ລະດັບແພັກເກັດ ແລະ ການຄວບຄຸມຄວາມຄັ່ງ.
- `MULTIPLEX_RELAY`: ຮູບແບບເຟຣມທີ່ໃຊ້ຊ້ຳໃນເຣເລ.
- `MAY_FRAGMENT`: ບໍ່ສາມາດຮັບປະກັນວ່າຈະບໍ່ມີການແບ່ງສ່ວນ, ຈຶ່ງຂ້າມການກວດຫາ MTU ໃນທິດຂຶ້ນ.

### `RxMeta`

ຂໍ້ມູນເມຕາຫຼັງຮັບສຳເລັດ: `len` ຈຳນວນໄບທີ່ໃຊ້ງານໄດ້, `src` ທີ່ຢູ່ຝ່າຍກົງຂ້າມ, `gso_seg` ຈຳນວນສ່ວນຍ່ອຍທີ່ລວມກຸ່ມ, `ecn` ບິດ ECN, `head` ຕຳແໜ່ງເລີ່ມຕົ້ນຂອງຂໍ້ມູນທີ່ຍັງບໍ່ໄດ້ຜ່ານການຫຼຸດຜ່ອນ ແລະ `buf_idx` ດັດຊະນີຊ່ອງ. `plain` ສ້າງຄ່າເລີ່ມຕົ້ນທີ່ບໍ່ມີຂໍ້ມູນການຫຼຸດຜ່ອນ.

### `AsyncLink` ແລະ `OwnedBuf`

`OwnedBuf` ແມ່ນບົດສະຫຼຸບຄວາມເປັນເຈົ້າຂອງຂອງບັບເຟີທີ່ຈັດການເປັນຊຸດ: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ຖ້າຄວາມຈຸບໍ່ພຽງພໍຈະສົ່ງຄືນ `false`), `truncate`, `capacity`, ພ້ອມທັງ `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` ທີ່ເລືອກໃຊ້ໄດ້. `Vec<u8>` ໄດ້ຈັດຕັ້ງຄຸນລັກສະນະນີ້ແລ້ວ.

`AsyncLink<B: OwnedBuf>` ບໍ່ຜູກກັບເວລາເຮັດວຽກ, future ທີ່ສົ່ງຄືນບໍ່ມີຂໍ້ຈຳກັດ `Send`:

- `meta`: ສົ່ງຄືນ `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: ຫຼັງສົ່ງ-ຮັບແລ້ວຈະຄືນບັບເຟີ, ສົ່ງຄືນ `(ຜົນໄດ້ຮັບ, buf)`.
- `recv_meta_from(buf)`: ພ້ອມກັບ `RxMeta`; `recv_meta_bytes` ຮັບເຂົ້າ `BytesMut` ໂດຍກົງ, backend ທີ່ບໍ່ສະໜັບສະໜູນຈະສົ່ງຄືນ `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ເສັ້ນທາງໄວແບບບໍ່ຂັດຂວາງ, `None` ໝາຍເຖິງ `WouldBlock` ຫຼື ບໍ່ສະໜັບສະໜູນ.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ການຈອງພື້ນທີ່ສ່ວນຫົວ, ການຫຸ້ມຫໍ່ໃນບ່ອນ ແລະ ການສົ່ງບັບເຟີທີ່ກຽມໄວ້ແລ້ວ.
