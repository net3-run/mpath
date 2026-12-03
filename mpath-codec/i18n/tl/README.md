# Magaang pag-encode at pag-decode ng binary

Ang `mpath-codec` ay nagbibigay sa mga transport protocol ng mga manual na isinulat na big-endian na primitive para sa pag-encode at pag-decode: mga integer na may takdang haba, mga canonical na LEB128 variable-length integer, mga RFC 9000 QUIC variable-length integer na may prefix na dalawang bit, at isang `Reader` na nagbibigay-daan sa zero-copy slicing.

Isinasama ang mga custom na tipo sa pamamagitan ng mga trait na `Encode` / `Decode`, nang hindi umaasa sa serialization framework at walang inilalaang intermediate buffer.

## Paggamit at mga interface

```rust
//! Ipinapakita ang round-trip na pag-encode/pag-decode gamit ang Writer/Reader at ang mga QUIC variable-length integer.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Isulat ang mga canonical na LEB128 variable-length integer at string
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Basahing muli nang zero-copy mula sa parehong buffer
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC variable-length integer na may prefix na dalawang bit
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` at `Decode`

Nagsusulat ang `Encode::encode(&self, w: &mut Writer)` sa buffer ng tumatawag; nagbabasa naman ang `Decode::decode(&mut Reader)` mula sa isang slice.

May mga implementasyon na para sa mga integer na may takdang haba, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` at mga tuple na may dalawang elemento. Ang mga byte string at string ay may prefix na habang LEB128; minarkahan ang `Option` ng `0` / `1`; big-endian ang lahat ng integer.

Ini-decode ng `decode_exact` ang buong slice at tinatanggihan ang mga sumusunod na byte. Kapag pinagana ang feature na `bytes`, suportado rin ang `Bytes`.

### `Writer` at `Reader`

Nagsusulat ang `Writer::new(&mut [u8])` mula sa isang fixed buffer at nagbabalik ng `BufferFull` kapag lumampas sa hangganan; ginagamit ang `position` / `rewind` para sa backfill o muling pagsulat, at maaaring isulat ng `fill_u32_be` ang haba sa inilaang posisyon. Ibinabalik ng `finish` ang slice na nasulat na.

Zero-copy ang pagbasa ng `Reader::new(&[u8])`. Nagbabalik ang `take(n)` ng hiniram na slice, kinukuha ng `take_rest` ang natitirang bahagi, kinokopya ng `array::<N>()` ang array na may takdang haba, at umuusad ang `skip`. Ginagamit ang `position` / `remaining` / `is_empty` para sa pagtukoy ng mga hangganan.

### Mga variable-length integer

Kinakalkula ng `varint::encoded_len` ang bilang ng byte ng LEB128; nagsusulat at nagbabasa ang `Writer::varint` at `Reader::varint`, at tinatanggihan ng pag-decode ang mga encoding na hindi pinakamaikli.

Pinangangasiwaan ng `varint::encode_quic` / `decode_quic` ang format ng RFC 9000 na may length prefix na dalawang bit, ibinabalik ng `quic_len` ang kinakailangang bilang ng byte (1, 2, 4 o 8), at ang `QUIC_MAX` ang pinakamataas na halaga.

### Mga helper function

- `encode_vec` / `decode_vec`: pag-encode at pag-decode ng vector na may prefix nang walang limitasyon sa bilang; limitado ng mga natitirang byte ang kapasidad sa pag-decode.
- `encode_slice` / `decode_vec_bounded`: para sa mga sitwasyong nangangailangan ng tahasang limitasyon, at sabay na limitado ng `max_len` at ng mga natitirang byte ang pag-decode.
- `encode_to_vec`: nagsusulat sa bagong nailaang buffer at awtomatikong dinodoble ang laki nito kapag nakatagpo ng `BufferFull`.
- `encode_u32_framed`: nagsusulat nang isang beses sa format na `[u32_be haba | payload]`.
- `encode_vec_uninit`: nagsusulat nang direkta sa hindi pa nasisimulang kapasidad upang maiwasan ang pag-zero.
