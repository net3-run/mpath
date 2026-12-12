# ການປັບແປ້ນກຸ້ນຂໍ້ມູນ ແລະ ແຍກຮູບແບບ ທີ່ອີງໃສ່ `ihash`

`mpath-obfs` ເພີດການປັບແປ້ນສາຍນ້ອຍ, ກວດກາຄວາມສົມບູນຂອງ tag ແລະ ົງໄປຮອຍ session ໃນ port ຮ່ວມ `O(1)` ເພື່ອການສົ່ງຂໍ້ມູນຫຼາຍເສັ້ນທາງ, ພ້ອມ [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ສາມາດຫໍ້ບໍລິໂພກເສັ້ນທາງ async ທຸກຢ່າງໄດ້ໂດຍ zero-copy.

ໂປຣໂຕຄອນມີ header ຄູງທີ່ຖືກກຳນົດ 2 ດັ່ງນີ້: ໂໄ້ຟ `ihash` ສຳລັບການປັບແປ້ນສາຍມີຂະໜາດ 20 ເບົ້າ（`wire_sid(8) | nonce(8) | tag(4)`）, ໂໄ້ຟ AEAD（`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`）ມີຂະໜາດ 32 ເບົ້າ（ເພີດ authentication tag 16 ເບົ້າ）, ທັງສອງຮູບແບບຮັບຮູ້ການແຍກຮູບແບບ session ໃນ port ຄູງ `O(1)`.

## ການປຽບທຽບ ຂໍ້ບາງ

${ ./bench/overview.md }

## ການໃຊ້ ແລະ ເຂດໂຕ

```rust
//! ເຫຼັງສະແດງການປັບແປ້ນກຸ້ນຂໍ້ມູນໃນບ່ອນດຽວດ້ວຍ `ObfsKey`, ການຈັດຕັ້ງ session `O(1)` ແລະ ການປີ້ນກຸ້ນໃນບ່ອນດຽວ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ປັບແປ້ນຂໍ້ມູນແປ້ນໃນບ່ອນດຽວ ແລະ ຂຽນ header ປັບແປ້ນ ກັບ tag ກວດກາ ໃນ 20 ເບົ້າທໍາອິດ
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // ການແຍກຮູບແບບ port ຮ່ວມບໍ່ຕ້ອງຮັບຮອງສະຖານະ session ສົມບູນ ກໍ່ສາມາດດຶງ session ID ໄດ້ `O(1)`
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // ກວດກາ tag ແລະ ສ້າງຂໍ້ມູນແປ້ນຄືນໃນບ່ອນດຽວ
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

ລາຍລະອຽດເຕັມເບິ່ງໄດ້ທີ່ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` ແລະ ຮູບແບບກຸ້ນ (Frame Format)

- `ObfsKey::from_uuid(uuid)`: ສ້າງ session routing ID, tag seed ແລະ random salt ຈາກ session UUID 16 ເບົ້າ.
- `ObfsKey::peek_session_id(pkt)`: ດຶງ `session_id()` ຈາກ header 20 ເບົ້າໄດ້ໂດຍບໍ່ຕ້ອງ decrypt payload.
- `seal_in_place` / `seal_into`: ໃນໂໄ້ຟ `ihash` ສ້າງ direction-distinguishing nonce, XOR keystream ແລະ tag 32 ບິດ; ເມື່ອ `ObfsMode` ເປີດ AEAD ຈະມີ `seal_aead_in_place`, `seal_aead256_in_place` ແລະ `seal_aegis_in_place` ສ່ວນເພີດ.
- `open_in_place` / `open_shift`: ກວດກາ session ID ແລະ tag 32 ບິດ ແລ້ວປີ້ນກຸ້ນໃນບ່ອນດຽວ.
- `open_in_place_table`: ເພີດ direction bit ແລະ replay table ສຳລັບຫຼາຍ sender ເຂົ້າໃນການກວດກາຂ້າງເທິງ, ເໝາະສຳລັບ server ທີ່ຕ້ອງໃຊ້ table ດຽວກັບ route ທີ່ເຄື່ອນທີ່ໄດ້ຂອງ session ເດີຍກັນ.

### ການຫໍ້ບໍລິໂພກເສັ້ນທາງ `ObfsLink`

ແທ້ຈິງ (implement) trait `AsyncLink<B>` ຂອງ [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- ການສົ່ງ-ຮັບແມ່ນປະຕິບັດການປັບແປ້ນ ແລະ ກວດກາໃນບ່ອນດຽວ ໃນ `OwnedBuf` ທີ່ caller ເປີດໃຫ້, ບໍ່ຕ້ອງຊື້ buffer ໃນ heap ແຕ່.
- `recv_meta_bytes` ປີ້ນກຸ້ນໃນບ່ອນດຽວທັນທີໃນ `BytesMut`, GRO segments ໃຊ້ຮັບຮອງ memory ດຽວກັນ; `try_recv_mmsg` ກວດກາໃນບ່ອນດຽວ ແລ້ວສົ່ງໂດຍ `RxMeta::head` ແລະ `buf_idx` ໂດຍບໍ່ຕ້ອງຍ້າຍຂໍ້ມູນ (zero-copy).
- ຜ່ານ `new_aead`, `new_aead256`, `new_aead256_shared` ແລະ `new_aegis` ສາມາດປິດໃຊ້ AES-128-GCM, direction-based AES-256-GCM ທີ່ໃຊ້ round key ຮ່ວມ ຫຼື AEGIS-128L, ແລະ ຈະມີ `open_aead_in_place`, `open_aead256_in_place` ແລະ `open_aegis_in_place` ຮ່ວມດ້ວຍ.
- ທຸກ constructor ຮັບໃຊ້ direction check ແລະ sliding replay window 2048 ບິດ ໂດຍ default; replay table ເລີ່ມຈາກ 8 sender ແລະ ເພີດແຕ່ຕ້ອງການ, ບັນຊີ server ທີ່ໃຊ້ multipath ແລະ hole-punching probe fanout. ໃຊ້ `without_replay_guard` ຝັດສະເໝີພໍ່ເມື່ອ upper layer ໄດ້ກວດກາໃນລະດັບດຽວກັນແລ້ວ.
- ທຸກ constructor ຈະຜ່ານ `getrandom` ເພື່ອກຳນົດ sender ID 23 ບິດ ເປັນກາງເພື່ອໃຫ້ route ທີ່ແປກກັນໃນ session ເດີຍກັນບໍ່ໃຊ້ nonce ດຽວກັນ; `with_tx_ctr` ປັບແຕ່ 40 ບິດຕໍ່ສຸດຂອງ packet sequence number, ຫຼືນຊົດສະເໝີພື້ນຜະນຸດເກີນກັບຄືນ `mpath_link::Error::NonceExhausted`.
- ຕໍ່ຕາມ (passthrough) ຄວາມສາມາດຂອງ `send_many` ແລະ Linux GSO batch send ຂອງເສັ້ນທາງຜູ້ໃຫ້ບໍລິການພື້ນຜິວ.

## ລາຍລະອຽດການປຽບທຽບ ຂໍ້ບາງ

${ ./bench/detail.md }
