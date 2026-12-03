# Ľahké binárne kódovanie a dekódovanie

`mpath-codec` poskytuje ručne napísané big-endian primitívy kódovania a dekódovania pre transportný protokol: pevnodĺžkové celé čísla, štandardné LEB128 premennodĺžkové celé čísla, RFC 9000 QUIC premennodĺžkové celé čísla s dvomi bitmi prefixu dĺžky a `Reader` s podporou zero-copy segmentov.

Vlastné typy sa pripájajú cez traits `Encode` / `Decode`, bez závislosti od serializačného rámca a bez alokácie medzistného bufferu.

## Použitie a rozhrania

```rust
//! Demonštrácia zápisu a čítania pomocou Writer/Reader a QUIC premennodĺžkových celých čísel.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Zapisanie štandardného LEB128 premennodĺžkového celého čísla a reťazca
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Naspäť prečítanie z toho istého bufferu s zero-copy
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC premennodĺžkové celé čísla s dvomi bitmi prefixu
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` a `Decode`

`Encode::encode(&self, w: &mut Writer)` zapisuje do bufferu volajúceho; `Decode::decode(&mut Reader)` číta zo segmentu.

Implementované pre pevnodĺžkové celé čísla, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` a dvojice. Pred bytovými reťazcami a reťazcami ide dĺžka v LEB128; `Option` je označené `0` / `1`; celé čísla sú vždy big-endian.

`decode_exact` dekóduje celý segment a odmieta nasledujúce byty. Po zapnutí funkcie `bytes` je navyše podporovaný `Bytes`.

### `Writer` a `Reader`

`Writer::new(&mut [u8])` zapisuje do pevného bufferu, prekročenie hraníc vráti `BufferFull`; `position` / `rewind` slúžia na dopísanie alebo prepísanie, `fill_u32_be` umožňuje dopísať dĺžku na rezervované miesto. `finish` vráti zápisovaný segment.

`Reader::new(&[u8])` číta s zero-copy. `take(n)` vráti požičaný segment, `take_rest` vezme zvyšok, `array::<N>()` skopíruje pevnodĺžkové pole, `skip` posunie pozíciu. `position` / `remaining` / `is_empty` slúžia na kontrolu hraníc.

### Premennodĺžkové celé čísla

`varint::encoded_len` vypočíta počet bytov LEB128; `Writer::varint` a `Reader::varint` zapisujú a čítajú, dekódovanie odmieta kódovanie, ktoré nie je najkratšie.

`varint::encode_quic` / `decode_quic` zpracúvajú formát s dvomi bitmi prefixu dĺžky podľa RFC 9000, `quic_len` vráti počet potrebných bytov (1, 2, 4 alebo 8), `QUIC_MAX` je maximálna hodnota.

### Pomocné funkcie

- `encode_vec` / `decode_vec`: kódovanie a dekódovanie prefixovaných vektorov bez horného limitu počtu; kapacita dekodovania je obmedzená zostávajúcimi bytmi.
- `encode_slice` / `decode_vec_bounded`: pre scenáre vyžadujúce explicitný limit, dekódovanie je súčasne obmedzené `max_len` a zostávajúcimi bytmi.
- `encode_to_vec`: zapisuje do novoprideleného bufferu, pri `BufferFull` sa kapacita automaticky zdvojnásobí.
- `encode_u32_framed`: jedným zápisom vytvorí `[u32_be dĺžka | data]`.
- `encode_vec_uninit`: zapisuje priamo do neinitializovanej kapacity, čím sa vyhne nulovému preplneniu.
