# Lehký binární kodek

`mpath-codec` poskytuje přenosovému protokolu ručně psané kódovací a dekódovací primitivy velkého endianného řazení: pevně délková celá čísla, normalizovaná LEB128 proměnně délková celá čísla, dvoubitové předponové proměnně délková celá čísla dle RFC 9000 QUIC a `Reader` s podporou nulového kopírování slice.

Připojení vlastních typů probíhá přes trait `Encode` / `Decode`, bez závislosti na serializačním frameworku a bez alokace mezipaměti.

## Použití a rozhraní

```rust
//! Ukázka zpětného kódování a dekódování přes Writer/Reader a QUIC proměnně délkových celých čísel.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Zapisuje normalizované LEB128 proměnně délkové celá čísla a řetězec
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Přečte zpět z téže bufferu bez kopírování
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Dvoubitové předponové proměnně délkové celá čísla dle RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` a `Decode`

`Encode::encode(&self, w: &mut Writer)` zapisuje do bufferu volajícího; `Decode::decode(&mut Reader)` čte ze slice.

Realizováno pro pevně délková celá čísla, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` a dvojice. Bajtové řetězce a řetězce mají předponu LEB128 délky; `Option` je značeno hodnotou `0` / `1`; celá čísla jsou vždy velkého endianného řazení.

`decode_exact` dekóduje celý slice a zamítá přetékající bity. Po zapnutí vlastnosti `bytes` je navíc podporován `Bytes`.

### `Writer` a `Reader`

`Writer::new(&mut [u8])` zapisuje do pevného bufferu; při překročení hranice vrátí `BufferFull`; `position` / `rewind` slouží k zpětnému doplnění nebo přepisu, `fill_u32_be` doplní délku na vyhrazené pozici. `finish` vrátí zapsaný slice.

`Reader::new(&[u8])` čte bez kopírování. `take(n)` vrátí půjčený slice, `take_rest` vezme zbytek, `array::<N>()` zkopíruje pevně délkové pole, `skip` posune. `position` / `remaining` / `is_empty` slouží k kontrolám hranic.

### Proměnně délková celá čísla

`varint::encoded_len` vypočítá počet bajtů LEB128; `Writer::varint` a `Reader::varint` zapisují a čtou, dekódování zamítá nelakoničtější kódování.

`varint::encode_quic` / `decode_quic` zpracovávají dvoubitový předponový formát délky dle RFC 9000; `quic_len` vrátí počet požadovaných bajtů (1, 2, 4 nebo 8); `QUIC_MAX` je maximální hodnota.

### Pomocné funkce

- `encode_vec` / `decode_vec`: kódování a dekódování vektoru s předponou délky bez horního limitu počtu prvků; kapacita při dekódování je omezena zbývajícími bity.
- `encode_slice` / `decode_vec_bounded`: pro scény vyžadující explicitní horní hranici; dekódování je omezeno jak `max_len`, tak zbývajícími bity.
- `encode_to_vec`: zapisuje do nově alokovaného bufferu; při `BufferFull` automaticky zdvojnásobuje.
- `encode_u32_framed`: jednou napsat `[u32_be délka | náklad]`.
- `encode_vec_uninit`: zapisuje přímo do neinitializované kapacity, vyhne se nulování.
