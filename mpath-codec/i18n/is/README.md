# Létt tvítölukóðun og afkóðun

`mpath-codec` veitir flutningsprotóllum handhandaðar stóraendakóðunar- og afkóðunarprím: fastlengdarheiltölur, staðlaðar LEB128 breytilegar heiltölur, RFC 9000 QUIC tveggja-bita forskeytis breytilegar heiltölur, og `Reader` sem leyfir skipti án upprifjara.

Með `Encode` / `Decode` eiginleikum geta sjálfsmóðuðar tegundir tengst, án þess að háðast raðverkakerfi eða úthlöggt milligeymslu.

## Notkun og viðmót

```rust
//! Sýnir rásröðun og -fríkóðun með Writer/Reader og QUIC breytilegar heiltölur.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Skrifar staðlaða LEB128 breytilega heildartölu og streng
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Les aftur úr sama buffer án upprifjara
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC tveggja-bita forskeytis breytilegar heiltölur
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` og `Decode`

`Encode::encode(&self, w: &mut Writer)` skrifar í buffer kallarans; `Decode::decode(&mut Reader)` les úr skiptu.

Kvæmt er fyrir fastlengdarheiltölur, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` og tvílögur. Bytastrengir og strengir hafa LEB128 lengd fyrir framan; `Option` merkir með `0` / `1`; heiltölur eru alltaf stóraenda.

`decode_exact` afkóðar heilda skiptu og hatar eftirfylgjandi bytjur. Ef `bytes` eiginleiki er virkjaður, er viðbættur stuðningur við `Bytes`.

### `Writer` og `Reader`

`Writer::new(&mut [u8])` skrifar úr fastri buffer; færi út af mörkum skilar `BufferFull`; `position` / `rewind` eru notuð til að endurritha eða endurskrifa, `fill_u32_be` getur fyllt lengd í forvarandi stað. `finish` skilar skiptunni sem var skrifuð.

`Reader::new(&[u8])` les án upprifjara. `take(n)` skilar láns-skiptu, `take_rest` tekur eftirstandandi hluta, `array::<N>()` heldur fastlengdarrað, `skip` fram. `position` / `remaining` / `is_empty` eru notuð til mörkveldu.

### Breytilegar heiltölur

`varint::encoded_len` reiknar fjölda LEB128-bytja; `Writer::varint` og `Reader::varint` skrifar og les, afkóðun hatar ef kóðunin er ekki skammasta.

`varint::encode_quic` / `decode_quic` meðhöndlar tveggja-bita lengdarforskeytis snið RFC 9000, `quic_len` skilar fjölda bytja sem þarf (1, 2, 4 eða 8), `QUIC_MAX` er hámarksgildið.

### Hjálparfall

- `encode_vec` / `decode_vec`: Kóðun og afkóðun vektara með forskeyti án fjöldaþróa; afkóðunargeta er takmörkuð af eftirstandandi bytjum.
- `encode_slice` / `decode_vec_bounded`: Aðeilar sem krefjast skyndilegs þróa; afkóðun er takmörkuð af bæði `max_len` og eftirstandandi bytjum.
- `encode_to_vec`: Skrifar í nýtt úthlöggt buffer; við `BufferFull` tvöfaldar sjálfvirk.
- `encode_u32_framed`: Skrifar í einu skrefi `[u32_be lengd | álags]`.
- `encode_vec_uninit`: Skrifar beint á óupphafsetta getu, undan núllstillingu.
