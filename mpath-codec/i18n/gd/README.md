# Codag/dhìog binir uachdarnach

`mpath-codec` a' toirt seachad prìomhannean codaid/dhìòg mòr-ùrd sgrìobhte-làimhe do phròtacail ghluasaid: slàn-àireamhan faid-sheasmhach, slàn-àireamhan LEB128 faid-atharraichte àbhaisteach, slàn-àireamhan faid-atharraichte le ro-mharc dà bhit do RFC 9000 QUIC, agus `Reader` le sliceadh gun chopa.

A' ceangal seòrsaichean pearsanta a-steach tro traits `Encode` / `Decode`, gun urram do fhrèam reatadh, agus gun sgeadhadh bifa meadhanach.

## Cleachdadh is eadar-aghaidh

```rust
//! Sealladh a' chuairt codaid/dhìòg Writer/Reader agus slàn-àireamhan faid-atharraichte QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // A' sgrìobhadh slàn-àireamhan LEB128 faid-atharraichte àbhaisteach is teacsa
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // A' leughadh air ais bho an aon bhufa gun chopa
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Slàn-àireamhan faid-atharraichte le ro-mharc dà bhit RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` is `Decode`

`Encode::encode(&self, w: &mut Writer)` a' sgrìobhadh don bhufa an neach-gairm; `Decode::decode(&mut Reader)` a' leughadh bho shlias.

Air a chur an gnìomh airson slàn-àireamhan faid-sheasmhach, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` is còpan. Tha faid LEB128 aig ceann sreathan bit is teacsa; tha `Option` air a chomharrachadh le `0` / `1`; tha slàn-àireamhan ann am mòr-ùrd a-mhàin.

`decode_exact` a' dhìogadh an t-slias gu lèir is a' cur às do bhithichean a leanas. Nuair a tha am feart `bytes` air a chur an comas, tha taic a bharrachd ri `Bytes`.

### `Writer` is `Reader`

`Writer::new(&mut [u8])` a' sgrìobhadh bho bhufa stèidhichte, a' tilleadh `BufferFull` ma thèid thairis air an t-sràig; `position` / `rewind` airson a' lìnigeadh air ais no a' sgrìobhadh a-rithist, faodaidh `fill_u32_be` faid a chur a-steach aig àite a chaidh a shàbhaladh. `finish` a' tilleadh an t-slias a chaidh a sgrìobhadh.

`Reader::new(&[u8])` a' leughadh gun chopa. `take(n)` a' tilleadh slias air a bhùth, `take_rest` a' gabhail a' phàirt a dh'fheumas, `array::<N>()` a' copachd cùl faid stèidhichte, `skip` a' gluasad air adhart. `position` / `remaining` / `is_empty` airson sgrùdadh sràg.

### Slàn-àireamhan faid-atharraichte

`varint::encoded_len` a' àireamhangadh an àireamh bitichean LEB128; `Writer::varint` is `Reader::varint` a' sgrìobhadh is a' leughadh, tha an dhìog a' cur às do chodach nach eil cho goirid sa 's gabh.

`varint::encode_quic` / `decode_quic` a' làimhseachadh cruth ro-mharc faid dà bhit RFC 9000, `quic_len` a' tilleadh an àireamh bitichean a th' airson (1, 2, 4 no 8), `QUIC_MAX` mar an luach as motha.

### Foincsean cuideachaidh

- `encode_vec` / `decode_vec`: codag/dhìog vectearan le ro-mharc gun uachdar àireimh; tha comas a' dhìòig air a chuingealachadh le na bitichean a dh'fheumas.
- `encode_slice` / `decode_vec_bounded`: airson suidheachaidhean far a bheil uachdar sònraichte a dhìth, tha a' dhìog air a chuingealachadh le `max_len` is na bitichean a dh'fheumas aig an aon àm.
- `encode_to_vec`: a' sgrìobhadh don bhufa ùr air a roinn, a' dualadh gu fèin-obrach nuair a chithear `BufferFull`.
- `encode_u32_framed`: a' sgrìobhadh `[u32_be faid | luchd]` ann an aon ghabhal.
- `encode_vec_uninit`: a' sgrìobhadh gu dìreach air comas nach eil air a thòiseachadh, a' seachnadh nulladh.
