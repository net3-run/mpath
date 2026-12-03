# ການທ້ອງຖື/ອ່ານຂໍ້ມູນບລານາລິແບບເກັ່ງ

`mpath-codec` ໃຫ້ປັກເກຣມການທ້ອງຖື/ອ່ານແບບຂຽນມືສຳລັບໂປຣຕົກ transport: ຈຳນວນຖ້ວນແບບສະໜາມ, ຈຳນວນຖ້ວນ LEB128 ແບບຍາວຕາມແນວແບບມາດຕະຖານ, ຈຳນວນຖ້ວນແບບຍາວຕາມແນວທີ່ມີ prefix ສອງບິດຕ້າງ RFC 9000 QUIC, ແລະ `Reader` ທີ່ສາມາດຕັດ slice ໄດ້ໂດຍບໍ່ຕ້ອງສຳເນີສຶ່ງ.

ໃຊ້ trait `Encode` / `Decode` ເພື່ອຕະກຳປະເພດຂໍ້ມູນເອີ້ນມາດ້ວຍຕົນເອງ, ບໍ່ອາໄສ framework ທ້ອງຖືຂໍ້ມູນ, ແລະບໍ່ສ້າງ buffer ຕາມກາງ.

## ການໃຊ້ ແລະ ໂຕໄວ

```rust
//! ຕະເລີ່ມການທ້ອງຖື/ອ່ານ Writer/Reader ພ້ອມ QUIC ຈຳນວນຖ້ວນແບບຍາວຕາມແນວ.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // ຂຽນຈຳນວນຖ້ວນ LEB128 ແບບຍາວຕາມແນວແບບມາດຕະຖານ ແລະ ສາມ
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // ອ່ານກັບຄືນຈາກ buffer ດຽວກັນໂດຍບໍ່ຕ້ອງສຳເນີສຶ່ງ
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // ຈຳນວນຖ້ວນແບບຍາວຕາມແນວ RFC 9000 QUIC ທີ່ມີ prefix ສອງບິດຕ້າງ
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` ແລະ `Decode`

`Encode::encode(&self, w: &mut Writer)` ຂຽນເຂື້ອ buffer ຂອງຜູ້ເອີ້ນ; `Decode::decode(&mut Reader)` ອ່ານຈາກ slice.

ໄດ້ຈັດຕັ້ງແລ້ວສຳລັບຈຳນວນຖ້ວນແບບສະໜາມ, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` ແລະ tuple. ສາມຂໍ້ມູນ (byte sequence) ແລະ ສາມມີຄວາມຍາວ LEB128 ຕັ້ງໄວ້ເຄີຍ; `Option` ອາໄສ `0` / `1` ເພື່ອສັງເກດ; ຈຳນວນຖ້ວນໝູ່ແບບ big-endian.

`decode_exact` ອ່ານ slice ທັງໝົດ ແລະ ລະເວັ້ນ byte ທີ່ເກີນ. ເມື່ອຕ້ອງໄວ້ feature `bytes` ຈະຮອງຮັບ `Bytes` ສ່ວນເພີ່ມ.

### `Writer` ແລະ `Reader`

`Writer::new(&mut [u8])` ຂຽນຈາກ buffer ທີ່ກຳນົດ, ຖ້າເກີນຂອບຈະກັຄັ້ງ `BufferFull`; `position` / `rewind` ໃຊ້ຢູ່ບ້າງຄືນ ຫຼື ຂຽນຄືນ, `fill_u32_be` ສາມາດຂຽນຄວາມຍາວໄວ້ເຄີຍໃນຕຳແໜ່ງທີ່ຄັດໄວ້. `finish` ກັຄັ້ງ slice ທີ່ຂຽນແລ້ວ.

`Reader::new(&[u8])` ອ່ານໂດຍບໍ່ຕ້ອງສຳເນີສຶ່ງ. `take(n)` ກັຄັ້ງ slice ແບບແນ່ນອນ, `take_rest` ເອີ້ນສ່ວນທີ່ເຫຼືອ, `array::<N>()` ສຳເນີສຶ່ງ array ທີ່ກຳນົດຍາວ, `skip` ໄປໜ້າ. `position` / `remaining` / `is_empty` ໃຊ້ຢູ່ກວດສອບຂອບເຂດ.

### ຈຳນວນຖ້ວນແບບຍາວຕາມແນວ

`varint::encoded_len` ຄຳນວນຈຳນວນ byte ຂອງ LEB128; `Writer::varint` ແລະ `Reader::varint` ຂຽນ/ອ່ານ, ການອ່ານຈະລະເວັ້ນການທ້ອງຖືທີ່ບໍ່ແມ່ນແບບຍາວສັ້ນສຸດ.

`varint::encode_quic` / `decode_quic` ຕັ້ງແມ່ນການຮູບແບບຄວາມຍາວ prefix ສອງບິດຕ້າງ RFC 9000, `quic_len` ກັຄັ້ງຈຳນວນ byte ທີ່ຕ້ອງການ (1, 2, 4 ຫຼື 8), `QUIC_MAX` ເປັນຄ່າສູງສຸດ.

### ຟັງຊັນຊ່ວຍເຫຼືອ

- `encode_vec` / `decode_vec`: ການທ້ອງຖື/ອ່ານ vector ທີ່ມີ prefix ທີ່ບໍ່ມີຂອບເດີຍຈຳນວນ; ຄວາມສາມາດອ່ານຂໍ້ມູນກຳກັດດ້ວຍ byte ທີ່ເຫຼືອ.
- `encode_slice` / `decode_vec_bounded`: ແຜ່ນທີ່ຕ້ອງການຂອບເດີຍຊັດເຈນ, ການອ່ານຂໍ້ມູນກຳກັດດ້ວຍ `max_len` ແລະ byte ທີ່ເຫຼືອ.
- `encode_to_vec`: ຂຽນເຂື້ອ buffer ທີ່ສ້າງໃໝ່, ເມື່ອພົ້ງ `BufferFull` ຈະເພີ່ມຄາບເຫດສະເໝີ.
- `encode_u32_framed`: ຂຽນເປັນ `[u32_be ຄວາມຍາວ | payload]` ໃນບ້າງເທື່ອ.
- `encode_vec_uninit`: ຂຽນໄປໃນ capacity ທີ່ຍັງບໍ່ເຄີຍ init, ເພື່ອກຳຈັດບໍ່ຕ້ອງ zero.
