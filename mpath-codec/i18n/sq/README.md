# Kodim–dekodim binar i lehtë

`mpath-codec` ofron për protokolin e transmetimit primare kodimi–dekodimi të shkruar me dorë në rendin e madh-endian: integre me gjatësi fiks, integre me gjatësi të ndryshueshme LEB128 standarde, integre me gjatësi të ndryshueshme me prefiks dy-bitar sipas RFC 9000 QUIC, si dhe një `Reader` i cili mbështet prerje me zero-copy.

Përmes tërësive `Encode` / `Decode` integrohen tipe të personalizuara, pa varësi nga korniza e serializimit dhe pa alokim bufferi të mesëm.

## Përdorimi dhe interfacet

```rust
//! Shembull i kodimit–dekodimit të rrugës Writer/Reader dhe integrave QUIC me gjatësi të ndryshueshme.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Shkruan integer me gjatësi të ndryshueshme LEB128 standarde dhe varg
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lexon prapa nga i njëjti buffer me zero-copy
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Integre me gjatësi të ndryshueshme me prefiks dy-bitar sipas RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` dhe `Decode`

`Encode::encode(&self, w: &mut Writer)` shkruan te bufferi i thirrësit; `Decode::decode(&mut Reader)` lexon nga prerja.

Është zbatuar për integre me gjatësi fiks, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` dhe tupa dy-elementëshe. Vargjet e byte-ve dhe vargjet kanë prefiks LEB128 të gjatësisë; `Option` shënohet me `0` / `1`; integrat janë gjithmonë në rendin e madh-endian.

`decode_exact` dekodon tërë prerën dhe refuzon byte-et e tepërta. Pas aktivizimit të veçorisë `bytes`, mbështetet shtesë `Bytes`.

### `Writer` dhe `Reader`

`Writer::new(&mut [u8])` shkruan nga një buffer i fiksuar; te kufiri kthen `BufferFull`; `position` / `rewind` shërbejnë për mbushje të pasme ose rishkrim, ndërsa `fill_u32_be` mund të plotësojë gjatësinë në vendin e rezervuar. `finish` kthen prerën e shkruar.

`Reader::new(&[u8])` lexon me zero-copy. `take(n)` kthen një referencë të prerjes, `take_rest` merr pjesën e mbetur, `array::<N>()` kopjon një array me gjatësi fiks, `skip` përparon. `position` / `remaining` / `is_empty` përdoren për vlerësimin e kufijve.

### Integre me gjatësi të ndryshueshme

`varint::encoded_len` llogarit numrin e byte-ve LEB128; `Writer::varint` dhe `Reader::varint` shkrin/lexojnë, ndërsa dekodimi refuzon kodimet jo të shkurtuara.

`varint::encode_quic` / `decode_quic` trajtojnë formatin me prefiks gjatësi dy-bitar sipas RFC 9000, `quic_len` kthen numrin e byte-ve të nevojshëm (1, 2, 4 ose 8), ndërsa `QUIC_MAX` është vlera maksimale.

### Funksione ndihmëse

- `encode_vec` / `decode_vec`: kodim–dekodim i vektorëve me prefiks pa kufim numerik; kapaciteti i dekodimit kufizohet nga byte-et e mbetur.
- `encode_slice` / `decode_vec_bounded`: për skenat që kërkojnë kufizim të eksplikuar; dekodimi kufizohet njëkohësisht nga `max_len` dhe byte-et e mbetur.
- `encode_to_vec`: shkruan në një buffer të ri alokuar; në rast `BufferFull`, rrit automatikisht kapacitetin.
- `encode_u32_framed`: shkruan në një hap `[u32_be gjatësi | barrë]`.
- `encode_vec_uninit`: shkruan drejtpërdrejt mbi kapacitetin e pazhvendosur, duke shmangur pastrimin me zero.
