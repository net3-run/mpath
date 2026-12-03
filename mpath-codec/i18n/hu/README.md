# Könnyűsúlyú bináris kódolás/dekódolás

`mpath-codec` kézzel írt nagy-endián kódolási/dekódolási primitíveket nyújt a továbbítási protokolloknak: fixhosszú egészek, szabványos LEB128 változóhosszú egészek, RFC 9000 QUIC két bites előtagú változóhosszú egészek, valamint nullamásolású szeletekre bontható `Reader`.

Az `Encode` / `Decode` trait-eken keresztül csatlakoztathatók egyedi típusok, szerializációs keretrendszerre támaszkodás nélkül, és közbenső puffer allocálása nélkül.

## Használat és interfész

```rust
//! Writer/Reader oda-vissza kódolás/dekódolás és QUIC változóhosszú egész bemutatása.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Szabványos LEB128 változóhosszú egész és string írás
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Ugyanabból a pufferből nullamásolású visszaolvasás
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC két bites előtagú változóhosszú egész
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` és `Decode`

`Encode::encode(&self, w: &mut Writer)` a hívó pufferébe ír; `Decode::decode(&mut Reader)` szeletből olvas.

Megvalósítva fixhosszú egészekhez, `bool`-hoz, `&str` / `String`-hez, `&[u8]` / `Vec<u8>`-hez, `[u8; N]`-hez, `Option<T>`-hez és párhoz. A bájtsorozatokat és stringeket LEB128 hossz előzi meg; az `Option` `0` / `1` jelölést használ; az egészek mindig nagy-endián sorrendben vannak.

A `decode_exact` az egész szeletet dekódolja, és elutasítja a követő bayteket. A `bytes` feature engedélyezése esetén a `Bytes` típus is támogatott.

### `Writer` és `Reader`

A `Writer::new(&mut [u8])` fix pufferből ír; a határon túli írás `BufferFull`-t ad. A `position` / `rewind` visszajelöléshez vagy újrakiíráshez használható, a `fill_u32_be` pedig a fenntartott pozícióba írja vissza a hosszot. A `finish` a felírt szeletet adja vissza.

A `Reader::new(&[u8])` nullamásolású olvasás. A `take(n)` kölcsönözött szeletet ad, a `take_rest` a maradékot, az `array::<N>()` fixhosszú tömböt másol, a `skip` pedig előre léptet. A `position` / `remaining` / `is_empty` határértékekhez használható.

### Változóhosszú egészek

A `varint::encoded_len` a LEB128 bájtszámát adja; a `Writer::varint` és `Reader::varint` írás-olvasásra szolgál, a dekódolás elutasítja a nem legrövidebb kódolást.

A `varint::encode_quic` / `decode_quic` az RFC 9000 két bites hossz-előtagú formátumát kezeli, a `quic_len` a szükséges bájtszámot adja (1, 2, 4 vagy 8), a `QUIC_MAX` pedig a maximális érték.

### Segédfüggvények

- A `encode_vec` / `decode_vec`: előtagsú vektorkódolás/dekódolás mennyiségkorlát nélkül; a dekódolási kapacitás a maradó bájtokra korlátozódik.
- A `encode_slice` / `decode_vec_bounded`: explicit felsőkorlátot igénylő esetekhez, a dekódolás egyaránt a `max_len` és a maradó bájtok által korlátozott.
- A `encode_to_vec`: újonnan alloktált pufferbe ír, `BufferFull` esetén automatikusan megduplázza.
- A `encode_u32_framed`: egy lépésben `[u32_be hossz | adat]` formátumba ír.
- A `encode_vec_uninit`: közvetlenül az inicializálatlan kapacitásba ír, elkerülve a nullázást.
