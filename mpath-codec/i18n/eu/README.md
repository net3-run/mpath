# Kodekadeg binario arina

`mpath-codec` transmitiseio-protokoloari eskuan idatzitako big-endian kodekadeg-primitiboak ematen dizkio: luze finkoko zenbakiak, LEB128 luze aldakorreko zenbaki kanonikoak, RFC 9000 QUIC bi-bit aurrezkariko luze aldakorreko zenbakiak, eta zero-kopiako zatiak ebakitzen dituen `Reader` bat.

`Encode` / `Decode` ezaugarrietatik sartu daitezke mota propioak; ez da sarbide-kerketara menpetua, eta ez da bufer artekorik esleitzen.

## Erabilera eta interfazeak

```rust
//! Idazle/Irakurle kodekadeg doana-ibilbidea eta QUIC luze aldakorreko zenbakiak adierazten ditu.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // LEB128 luze aldakorreko zenbaki kanonikoak eta kateak idatzi
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Bufer berean zero-kopiarekin irakurri berriro
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC bi-bit aurrezkariko luze aldakorreko zenbakiak
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` eta `Decode`

`Encode::encode(&self, w: &mut Writer)` deitzailearen buferan idazten du; `Decode::decode(&mut Reader)` zatitik irakurten du.

Luze finkoko zenbakiak, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` eta bikoteentzat inplementatuta daude. Byte-kateek eta kateek LEB128 luzea aurrezkariko dute; `Option`-ek `0` / `1` markatzailea erabiltzen du; zenbakiak beti big-endian ordenan daude.

`decode_exact` zatiketa osoa deskodekatzen du eta atzeko byteak baztertzen ditu. `bytes` ezaugarri gaituta, `Bytes` ere laguntzen du.

### `Writer` eta `Reader`

`Writer::new(&mut [u8])` bufer finkotik idazten du; muga gainditzean `BufferFull` itzultzen du. `position` / `rewind` atzeapenerako edo berridazteko; `fill_u32_be` aurretik erreserbaturiko posizioan luzea osatzeko. `finish`-ek idatzitako zatiak itzultzen ditu.

`Reader::new(&[u8])` zero-kopiarekin irakurten du. `take(n)` maileguko zati bat ematen du, `take_rest` gerorako partea hartzen du, `array::<N>()` luze finkoko artxibo kopiatzen du, `skip` aurrera eramaten du. `position` / `remaining` / `is_empty` mugak egiaztatzeko.

### Luze aldakorreko zenbakiak

`varint::encoded_len` LEB128 byte kopurua kalkulatzen du; `Writer::varint` eta `Reader::varint` idazten eta irakurtzen dute; deskodetzeak kodetze bide-laburrena ez dena baztertzen du.

`varint::encode_quic` / `decode_quic` RFC 9000 bi-bit luze aurrezkariko formatua kudeatzen dute; `quic_len` behar den byte kopurua ematen du (1, 2, 4 edo 8); `QUIC_MAX` gehienezko balioa da.

### Funtsion laguntzaileak

- `encode_vec` / `decode_vec`: aurrezkariko bektoreen kodekadeg mugapenik gabe; deskodetzea gerako byteek mugatzen da.
- `encode_slice` / `decode_vec_bounded`: mugapen esplizitza behar den kasuetarako; deskodetzea `max_len` eta gerako byteek batera mugatzen dute.
- `encode_to_vec`: bufer berri bateran idazten du; `BufferFull` aurkitzean automatikoki bikoizten du.
- `encode_u32_framed`: idazkera bakarrean `[u32_be luze | karga]` formatuan.
- `encode_vec_uninit`: ez-batasuneko kapacitatean zuzenean idazten du, zerotik ateratzeko.
