# Lengvi binariniai kodavimo ir dekodavimo primityvai

`mpath-codec` transporto protokolui suteikia ranka užrašytus didelės tvarkos kodavimo ir dekodavimo primityvus: fiksuoto ilgio sveikuosius skaičius, standartinį LEB128 kintamo ilgio sveikuosius skaičius, RFC 9000 QUIC dviejų bitų prefikso kintamo ilgio sveikuosius skaičius bei nulio kopijavimo skiltinį `Reader`.

Per `Encode` / `Decode` bruožus prisijungiami vartotojo tipai, nesiremiant į serializacijos rėmelius ir nepriskiriant tarpinių buferių.

## Naudojimas ir sąsaja

```rust
//! Demonstruoja Writer/Reader grįžtamojo ciklo kodavimą ir dekodavimą bei QUIC kintamo ilgio sveikuosius.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Įrašo standartinį LEB128 kintamo ilgio sveikuosius skaičių ir eilutę
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Nulio kopijavimo skaito iš to paties buferio
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC dviejų bitų prefikso kintamo ilgio sveikuosius skaičius
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` ir `Decode`

`Encode::encode(&self, w: &mut Writer)` įrašo į kvietimo buferį; `Decode::decode(&mut Reader)` skaito iš skiltinio.

Įgyvendinta fiksuoto ilgio sveikiesiems, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` ir poroms. Baitų eilutės ir eilutės turi LEB128 ilgį prefikse; `Option` ženklinama `0` / `1`; sveikieji visada didelės tvarkos.

`decode_exact` dekoduoja visą skiltį ir atmeta likuties bajtus. Įgalinus `bytes` savybę, papildomai palaikomas `Bytes`.

### `Writer` ir `Reader`

`Writer::new(&mut [u8])` įrašo iš fiksuoto buferio, perėjus ribą grąžina `BufferFull`; `position` / `rewind` naudojami grąžinimui ar perkūrimui, `fill_u32_be` gali pildyti ilgį rezervuotoje vietoje. `finish` grąžina įrašytą skiltį.

`Reader::new(&[u8])` skaito be kopijavimo. `take(n)` grąžina skaitiną skiltį, `take_rest` paima likusią dalį, `array::<N>()` kopijuoja fiksuoto ilgio masyvą, `skip` juda toliau. `position` / `remaining` / `is_empty` naudojami ribų nustatymui.

### Kintamo ilgio sveikieji

`varint::encoded_len` apskaičiuoja LEB128 baitų skaičių; `Writer::varint` ir `Reader::varint` įrašo ir skaito, dekodavimas atmeta ne trumpiausius kodavimus.

`varint::encode_quic` / `decode_quic` tvarko RFC 9000 dviejų bitų ilgio prefikso formatą, `quic_len` grąžina reikalingą baitų skaičių (1, 2, 4 arba 8), `QUIC_MAX` yra didžiausia reikšmė.

### Pagalbines funkcijos

- `encode_vec` / `decode_vec`: su prefikso vektoriaus kodavimas ir dekodavimas be kiekio ribos; dekodavimo talpa ribojama likusiais bajtais.
- `encode_slice` / `decode_vec_bounded`: scenarijai, kuriems reikia aiškios ribos; dekodavimas kartu ribojamas `max_len` ir likusiais bajtais.
- `encode_to_vec`: įrašo į naujai priskirtą buferį, susidūrus su `BufferFull` automatiškai dvigubina.
- `encode_u32_framed`: vieną kartą įrašo `[u32_be ilgis | našuma]`.
- `encode_vec_uninit`: tiesiogiai įrašo į neinicializuotą talpą, vengdamas nulinimo.
