# Kerge binaarne kodeerimine ja dekodeerimine

`mpath-codec` pakub transpordiprotokollile käsitsi kirjutatud suureendi järjekorra kodeerimise ja dekodeerimise primitiive: fikse pikkusega täisarvud, standardne LEB128 muutuv pikkusega täisarv, RFC 9000 QUIC kaksbiitilise eelprefiksi muutuv pikkusega täisarv ning nullkooje viiludega `Reader`.

Kohandatud tüüpide liidetakse `Encode` / `Decode` tunnuste kaudu, ilma seerialiseerimisraamistikule toetumata ja ilma vaheliste puhvrite eraldamiseta.

## Kasutamine ja liidesed

```rust
//! Näitab Writeri ja Readeri ringreiside kodeerimist ning dekodeerimist ja QUIC muutuv pikkusega täisarve.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Kirjuta standardne LEB128 muutuv pikkusega täisarv ja sõne
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Loeta nullkoojega sama puhvrist tagasi
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC kaksbiitilise eelprefiksi muutuv pikkusega täisarv
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` ja `Decode`

`Encode::encode(&self, w: &mut Writer)` kirjutab kutseja puhvri; `Decode::decode(&mut Reader)` loeb viilust.

Implementeeritud fikse pikkusega täisarvude, `bool`i, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` ja paarisuste jaoks. Baidilahad ja sõnad on ette pandud LEB128 pikkusega; `Option` märgitakse `0` / `1`-ga; täisarvud on alati suureendi järjekorras.

`decode_exact` dekodeerib kogu viilu ja keelab järeljäänud baidid. Funktsionaalsuse `bytes` lubamisel toetatakse lisaks `Bytes`i.

### `Writer` ja `Reader`

`Writer::new(&mut [u8])` kirjutab fiksest puhvrist; piiri ületamisel tagastatakse `BufferFull`; `position` / `rewind` täidab või kirjutab uuesti, `fill_u32_be` võimaldab kirjutada pikkuse reserveeritud asukoha. `finish` tagastab kirjutatud viilu.

`Reader::new(&[u8])` loeb nullkoojega. `take(n)` tagastab laenuviilu, `take_rest` võtab jäänud osa, `array::<N>()` kopeerab fikse pikkusega massiivi, `skip` liigub edasi. `position` / `remaining` / `is_empty` aitavad piire määramisel.

### Muutuv pikkusega täisarvud

`varint::encoded_len` arvutab LEB128 baidide arvu; `Writer::varint` ja `Reader::varint` kirjutavad ja loevad, dekodeerimine keelab mitte-lühima koodimise.

`varint::encode_quic` / `decode_quic` käsitsevad RFC 9000 kaksbiitilist pikkuse eelprefiksi formaati, `quic_len` tagastab vajalike baidide arvu (1, 2, 4 või 8), `QUIC_MAX` on maksimaalne väärtus.

### Abifunktsioonid

- `encode_vec` / `decode_vec`: eelprefiksiga vektorite kodeerimine ja dekodeerimine ilma arvu ülem piirita; dekodeerimise maht on piiratud jäänud baididega.
- `encode_slice` / `decode_vec_bounded`: stsenaariumid, kus on vaja selget ülem piiri, dekodeerimist piiravad korraga `max_len` ja jäänud baidid.
- `encode_to_vec`: kirjutab uude eraldatud puhvri, kohtab `BufferFull`i ja suurendab mahtu automaatselt kaks korda.
- `encode_u32_framed`: kirjutab korraga vormingus `[u32_be pikkus | koorem]`.
- `encode_vec_uninit`: kirjutab otse mitte-initsialiseeritud mahule, vältides nullimist.
