# Eanchódú/díochódú binéireach éadrom

Tugann `mpath-codec` phríomhghnéithe eanchódaithe/díochódaithe mór-beann lámhdhéanta do phrótacal aistrithe: slonnáin fhadha seasta, slonnáin athfhhada LEB128 inbhail, slonnáin athfhhada réamhfhíoch dhá-bhite QUIC ó RFC 9000, agus `Reader` a fhéadfar gearrtha gan chóipeáil.

Bainistítear do shoinseacha custamacha trí na tréithe `Encode` / `Decode`, gan brath ar chruinneas sraitheachta, agus gan buafán idirmheánach a dháil.

## Úsáid agus comhéadan

```rust
//! Sampla eanchódaithe/díochódaithe timthriallach Writer/Reader agus slonnáin athfhhada QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Scríobh slonnáin athfhhada LEB128 inbhail agus teaghlach
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Léamh ar an mhuafán céanna ar ais gan chóipeáil
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Slonnáin athfhhada réamhfhíoch dhá-bhite QUIC ó RFC 9000
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` agus `Decode`

Scríobhann `Encode::encode(&self, w: &mut Writer)` go buafán an glaoiche; léann `Decode::decode(&mut Reader)` ó ghearrthóg.

Tá siad curtha i bhfeidhm do shlonnáin fhadha seasta, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` agus péir. Tá fad LEB128 ar réamh na sraithe bainte agus na teaghlacha; aicíonn `Option` le `0` / `1`; i gcónaí mór-beann na slonnáin.

Díchódú `decode_exact` na gearrthóige iomláine agus diúltóidh sí báite beirte. Má chuirtear an gné `bytes` ar chumas, tacaítear le `Bytes` breise.

### `Writer` agus `Reader`

Scríobhann `Writer::new(&mut [u8])` ó bhuafán seasta; nuair a bhíonn sé thar an teorainn, faighear `BufferFull`; úsáidtear `position` / `rewind` chun cúlghlú agus athscríobh, is féidir le `fill_u32_be` fad a líonadh in áit arbh iarrthas é. Deirimid `finish` na gearrthóige a scríobhadh.

Léann `Reader::new(&[u8])` gan chóipeáil. Deirimid `take(n)` gearrthóg íoctha, a fháil ar an méid fágtha le `take_rest`, slonnáin fhadha seasta a chur in aghaidh le `array::<N>()`, agus a chur ar aghaidh le `skip`. Úsáidtear `position` / `remaining` / `is_empty` do shcrúdú teorainneacha.

### Slonnáin athfhhada

Ríomhann `varint::encoded_len` líon na mbaint LEB128; scríobhann/leann `Writer::varint` agus `Reader::varint`, agus díchódú a dhiúltódh codáin neamh-inbhail.

Dealraíonn `varint::encode_quic` / `decode_quic` foirmle fhada dhá-bhite ó RFC 9000, deirimid `quic_len` an líon bainte atá riachtanach (1, 2, 4 nó 8), is é `QUIC_MAX` an luach is mó.

### Feidhmeanna cabhrach

- `encode_vec` / `decode_vec`: eanchódú/díchódú veicteora réamhfhíochta gan teorainn uimhriúil; tá acmhainn díchódú srianta le mait atá fágtha.
- `encode_slice` / `decode_vec_bounded`: do chásanna a theastaíonn teorainn ghéar, tá an díchódú srianta le `max_len` agus le mait atá fágtha ar an gcéad chineál.
- `encode_to_vec`: scríobhann go buafán nua-dháilithe, agus má bhuaíonn `BufferFull`, méadaíonn sé go huathoibríoch.
- `encode_u32_framed`: scríobhann `[fad u32_be | ualaí]` ar aon phríosún.
- `encode_vec_uninit`: scríobhann go díreach ar acmhainn neamhthosaithe, éagóir a sheachaint.
