# Lightweight Binary Codec

`mpath-codec` provides hand-written big-endian encoding/decoding primitives for transport protocols: fixed-width integers, canonical LEB128 variable-length integers, RFC 9000 QUIC two-bit-prefix variable-length integers, and a `Reader` with zero-copy slicing.

Custom types plug in via the `Encode` / `Decode` traits, with no dependency on serialization frameworks and no intermediate buffer allocation.

## Usage and API

```rust
//! Demonstrates Writer/Reader round-trip encoding/decoding and QUIC variable-length integers.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Write canonical LEB128 variable-length integers and strings
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Read back from the same buffer with zero-copy slicing
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC two-bit-prefix variable-length integers
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` and `Decode`

`Encode::encode(&self, w: &mut Writer)` writes into the caller's buffer; `Decode::decode(&mut Reader)` reads from a slice.

Implementations are provided for fixed-width integers, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>`, and tuples. Byte strings and strings are prefixed with a LEB128 length; `Option` uses a `0` / `1` tag; all integers are big-endian.

`decode_exact` decodes the entire slice and rejects trailing bytes. With the `bytes` feature enabled, `Bytes` is additionally supported.

### `Writer` and `Reader`

`Writer::new(&mut [u8])` writes into a fixed buffer, returning `BufferFull` on overflow; `position` / `rewind` are used for backfilling or rewriting, and `fill_u32_be` writes a length at a reserved slot. `finish` returns the written slice.

`Reader::new(&[u8])` reads with zero-copy. `take(n)` returns a borrowed slice, `take_rest` takes the remainder, `array::<N>()` copies a fixed-size array, and `skip` advances. `position` / `remaining` / `is_empty` are used for boundary checks.

### Variable-Length Integers

`varint::encoded_len` computes the LEB128 byte count; `Writer::varint` and `Reader::varint` handle writing and reading, with decoding rejecting non-shortest encodings.

`varint::encode_quic` / `decode_quic` handle the RFC 9000 two-bit length-prefix format; `quic_len` returns the number of bytes needed (1, 2, 4, or 8); `QUIC_MAX` is the maximum value.

### Helper Functions

- `encode_vec` / `decode_vec`: length-prefixed vector codec with no element count limit; decode capacity is bounded by remaining bytes.
- `encode_slice` / `decode_vec_bounded`: for scenarios requiring an explicit upper bound, decoding is bounded by both `max_len` and remaining bytes.
- `encode_to_vec`: writes into a newly allocated buffer, doubling capacity automatically on `BufferFull`.
- `encode_u32_framed`: writes `[u32_be length | payload]` in one call.
- `encode_vec_uninit`: writes directly into uninitialized capacity, avoiding zeroing.
