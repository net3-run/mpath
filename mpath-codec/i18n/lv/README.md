# Viegla binārā kodēšana un dekodēšana

`mpath-codec` transporta protokoliem nodrošina ar roku rakstītus lielo kārtojuma kodēšanas un dekodēšanas primitīvus: fiksēta garuma veselos skaitļus, kanoniskos LEB128 mainīgā garuma veselos skaitļus, RFC 9000 QUIC divu bitu prefiksa mainīgā garuma veselos skaitļus, kā arī `Reader` ar nulles kopijas šķēlumiem.

Ar `Encode` / `Decode` trait pieslēdziet pielāgotus tipus, bez atkarības no serializācijas ietvariem un bez starpveida buferu alokācijas.

## Lietošana un saskarne

```rust
//! Demonstrē Writer/Reader turp-atpakaļ kodēšanu un dekodēšanu un QUIC mainīgā garuma veselos skaitļus.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Ieraksta kanoniskos LEB128 mainīgā garuma veselos skaitļus un virknes
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Nolasīt atpakaļ no tā paša bufera ar nulles kopiju
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC divu bitu prefiksa mainīgā garuma veseli skaitļi
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` un `Decode`

`Encode::encode(&self, w: &mut Writer)` raksta saucēja buferī; `Decode::decode(&mut Reader)` lasa no šķēluma.

Realizēts fiksēta garuma veseliem skaitļiem, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` un bināriem pāriem. Baitu virknēm un virknēm priekšā LEB128 garums; `Option` apzīmēts ar `0` / `1`; veseli skaitļi vienmēr lielo kārtojuma.

`decode_exact` dekodē visu šķēluma daļu un noraida papildu bītes. Iespējojot `bytes` funkcionalitāti, papildus tiek atbalstīts `Bytes`.

### `Writer` un `Reader`

`Writer::new(&mut [u8])` raksta no fiksēta bufera, izejot no robežām, atgriež `BufferFull`; `position` / `rewind` lieto atpakaļrakstīšanai vai pār rakstīšanai, `fill_u32_be` var papildināt garumu rezervētajā pozīcijā. `finish` atgriež ierakstīto šķēlumu.

`Reader::new(&[u8])` nolasīšana ar nulles kopiju. `take(n)` atgriež aizguļto šķēlumu, `take_rest` ņem atlikušo daļu, `array::<N>()` kopē fiksēta garuma masīvu, `skip` pārkāpj. `position` / `remaining` / `is_empty` lieto robežu noteikšanai.

### Mainīgā garuma veseli skaitļi

`varint::encoded_len` aprēķina LEB128 baitu skaitu; `Writer::varint` un `Reader::varint` raksta un lasa, dekodēšana noraida nevis īsākos kodējumus.

`varint::encode_quic` / `decode_quic` apstrādā RFC 9000 divu bitu garuma prefiksa formātu, `quic_len` atgriež nepieciešamo baitu skaitu (1, 2, 4 vai 8), `QUIC_MAX` ir maksimālā vērtība.

### Palīgfunkcijas

- `encode_vec` / `decode_vec`: kodēšana un dekodēšana ar prefiksu bez elementu skaita ierobežojuma; dekodēšanas kapacitāte ierobežota ar atlikušo baitu skaitu.
- `encode_slice` / `decode_vec_bounded`: scenāriji, kas prasa skaidru ierobežojumu, dekodēšana ierobežota gan ar `max_len`, gan ar atlikušo baitu skaitu.
- `encode_to_vec`: raksta jaunā alkatā buferī, saskaroties ar `BufferFull`, automātiski dubulto tā izmēru.
- `encode_u32_framed`: vienu reizi ieraksta `[u32_be garums | slodze]`.
- `encode_vec_uninit`: raksta tieši neinitializētā kapacitātē, izvairoties no nulles uzpildes.
