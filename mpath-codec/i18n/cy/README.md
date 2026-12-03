# Codio a dadgodio deuol ysgafn

`mpath-codec` yn darparu egino codio/dadgodio gawddor mewn trefn big-endian ar gyfer protocolau trosglwyddo: cyfanrifau hyd gyson, cyfanrifau hyd amrywiol LEB128 safonol, cyfanrifau hyd amrywiol gyda rhagosodell ddwy bit QUIC RFC 9000, a `Reader` sy'n gallu gylchu tranciau heb gopïo.

Yn cysylltu mathau addasol trwy nodweddion `Encode` / `Decode`, heb ddefnyddio fframwaith dilyniannu na storfa gyfrol.

## Defnydd a rhyngwyneb

```rust
//! Arddangos codio/dadgodio trosglwyddol Writer/Reader a chyfanrifau hyd amrywiol QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Ysgrifennu cyfanrifau hyd amrywiol LEB128 safonol a stringiau
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Darllenol o'r un storfa heb gopïo
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Cyfanrifau hyd amrywiol QUIC RFC 9000 gyda rhagosodell ddwy bit
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` a `Decode`

`Encode::encode(&self, w: &mut Writer)` yn ysgrifennu i storfa'r galw; `Decode::decode(&mut Reader)` yn darllen o dranc.

Wedi'i wneud ar gyfer cyfanrifau hyd gyson, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` a thub dwy. Mae stringiau o fith a stringiau wedi'u rhagosodio â hyd LEB128; mae `Option` wedi'i nodi â `0` / `1`; mae cyfanrifau bob amser mewn trefn big-endian.

`decode_exact` yn dadgodi'r tranc cyfan ac yn gwrthyddio bytholion gweddilliol. Wrth ysbrydoli'r nodwedd `bytes`, mae cefnogaeth ychwanegol ar gyfer `Bytes`.

### `Writer` a `Reader`

`Writer::new(&mut [u8])` yn ysgrifennu o storfa gyson; os oes gweithgaredd y tu hwnt i'r ffin, dychwylir `BufferFull`; defnyddir `position` / `rewind` i ail-lenwi neu ail-ysgrifennu; gall `fill_u32_be` lenwi hyd mewn lle wedi'i gadw. Mae `finish` yn dychwelyd y tranc a ysgrifennwyd.

`Reader::new(&[u8])` yn darllen heb gopïo. Mae `take(n)` yn dychwelyd tranc eiddo, mae `take_rest` yn cymryd y rhan gweddill, mae `array::<N>()` yn copïo drefyn ar hyd gyson, mae `skip` yn symud ymlaen. Defnyddir `position` / `remaining` / `is_empty` i wirio ffiniau.

### Cyfanrifau hyd amrywiol

Mae `varint::encoded_len` yn cyfrif nifer o fithau LEB128; mae `Writer::varint` a `Reader::varint` yn ysgrifennu a darllen; mae dadgodiad yn gwrthyddio codiadau nad ydynt yn byssaf.

Mae `varint::encode_quic` / `decode_quic` yn prosesu'r fformat rhagosodell hyd ddwy bit RFC 9000; mae `quic_len` yn dychwelyd nifer o fithau sydd eu hangen (1, 2, 4 neu 8); mae `QUIC_MAX` yn y gwerth mwyaf.

### Ffwythiannau cymorth

- `encode_vec` / `decode_vec`: codio/dadgodio fectorau â rhagosodell heb uchafswm nifer; mae gallu dadgodiad yn cael ei gyfyngu gan fithau gweddilliol.
- `encode_slice` / `decode_vec_bounded`: ar gyfer sefyllfaoedd sy'n gofyn am uchafswm glir, mae dadgodiad yn cael ei gyfyngu gan `max_len` a fithau gweddilliol gyda'i gilydd.
- `encode_to_vec`: yn ysgrifennu i storfa newydd sydd wedi'i dosbarthu; mae'n dwblu'n awtomatig pryd mae `BufferFull` yn cael ei gyrraedd.
- `encode_u32_framed`: yn ysgrifennu `[u32_be hyd | llwyth]` mewn un gweithred.
- `encode_vec_uninit`: yn ysgrifennu'n uniongyrchol ar gallywch heb ei gyfansoddi, gan osgoi clirio sero.
