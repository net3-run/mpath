# Codice e decodifica binari leggeri

`mpath-codec` fornisce primitive di codifica e decodifica big-endian hand-written per protocolli di trasporto: interi a lunghezza fissa, interi a lunghezza variabile LEB128 canonici, interi a lunghezza variabile con prefisso a due bit RFC 9000 QUIC, e un `Reader` con slicing a copia zero.

Integra tipi personalizzati tramite i trait `Encode` / `Decode`, senza dipendere da framework di serializzazione né allocare buffer intermedi.

## Uso e interfaccia

```rust
//! Dimostrazione di codifica/decodifica round-trip con Writer/Reader e interi a lunghezza variabile QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Scrittura di interi a lunghezza variabile LEB128 canonici e stringhe
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Lettura con copia zero dallo stesso buffer
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Interi a lunghezza variabile con prefisso a due bit RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` e `Decode`

`Encode::encode(&self, w: &mut Writer)` scrive nel buffer del chiamante; `Decode::decode(&mut Reader)` legge da una slice.

Implementato per interi a lunghezza fissa, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` e coppie. Le stringhe di byte e le stringhe sono precedute da una lunghezza LEB128; `Option` è marcata con `0` / `1`; gli interi sono sempre big-endian.

`decode_exact` decodifica l'intera slice e rifiuta i byte in coda. Con la feature `bytes` abilitata, supporta anche `Bytes`.

### `Writer` e `Reader`

`Writer::new(&mut [u8])` scrive da un buffer fisso e restituisce `BufferFull` in caso di sovraccarico; `position` / `rewind` per riempiere o riscrivere, `fill_u32_be` per scrivere la lunghezza in una posizione riservata. `finish` restituisce la slice scritta.

`Reader::new(&[u8])` legge con copia zero. `take(n)` restituisce una slice, `take_rest` prende la parte rimanente, `array::<N>()` copia un array a lunghezza fissa, `skip` avanza. `position` / `remaining` / `is_empty` per controlli di confine.

### Interi a lunghezza variabile

`varint::encoded_len` calcola il numero di byte LEB128; `Writer::varint` e `Reader::varint` scrivono e leggono, la decodifica rifiuta codifiche non minimali.

`varint::encode_quic` / `decode_quic` gestiscono il formato a prefisso di lunghezza a due bit RFC 9000; `quic_len` restituisce il numero di byte richiesti (1, 2, 4 o 8); `QUIC_MAX` è il valore massimo.

### Funzioni ausiliarie

- `encode_vec` / `decode_vec`: codifica e decodifica di vettori con prefisso senza limite di cardinalità; la capacità di decodifica è vincolata dai byte rimanenti.
- `encode_slice` / `decode_vec_bounded`: per scenari con limite esplicito; la decodifica è vincolata sia da `max_len` sia dai byte rimanenti.
- `encode_to_vec`: scrive in un buffer nuovo, raddoppia automaticamente in caso di `BufferFull`.
- `encode_u32_framed`: scrive in un'unica operazione `[lunghezza u32_be | payload]`.
- `encode_vec_uninit`: scrive direttamente su capacità non inizializzata, evitando lo zeroing.
