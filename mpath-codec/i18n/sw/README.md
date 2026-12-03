# Usimbaji na usimbuaji nyepesi wa binary

`mpath-codec` hutoa vitendo vya msingi vya usimbaji na usimbuaji wa big-endian vilivyoandikwa mahsusi kwa ajili ya itifaki za usafirishaji: namba kamili zenye upana uliowekwa, namba kamili sanifu za LEB128 zenye urefu unaobadilika, namba kamili za QUIC za RFC 9000 zenye urefu unaobadilika na kiambishi awali cha biti mbili, pamoja na `Reader` inayoruhusu kukata vipande bila kunakili.

Aina maalum huingizwa kupitia trait za `Encode` / `Decode`, bila kutegemea mfumo wa kufuatiisha data wala kutenga hifadhi za kati.

## Matumizi na API

```rust
//! Inaonyesha mzunguko kamili wa usimbaji na usimbuaji kwa Writer/Reader pamoja na namba kamili za QUIC zenye urefu unaobadilika.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Andika namba kamili sanifu za LEB128 zenye urefu unaobadilika na mfuatano wa herufi
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Soma tena kutoka kwenye hifadhi hiyo hiyo bila kunakili
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Namba kamili za QUIC za RFC 9000 zenye urefu unaobadilika na kiambishi awali cha biti mbili
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` na `Decode`

`Encode::encode(&self, w: &mut Writer)` huandika kwenye hifadhi ya mwitaji; `Decode::decode(&mut Reader)` husoma kutoka kwenye kipande.

Utekelezaji umepatikana tayari kwa namba kamili zenye upana uliowekwa, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` na tuple zenye vipengele viwili. Mipangilio ya baiti na mipangilio ya herufi hutanguliwa na urefu uliosimbwa kwa LEB128; `Option` huwekewa alama kwa `0` / `1`; namba kamili zote hutumia mpangilio wa big-endian.

`decode_exact` husimbua kipande kizima na kukataa baiti za ziada mwishoni. Kipengele cha `bytes` kikiwashwa, `Bytes` pia huauniwa.

### `Writer` na `Reader`

`Writer::new(&mut [u8])` huandika kwenye hifadhi ya ukubwa uliowekwa na kurejesha `BufferFull` inapozidi mipaka; `position` / `rewind` hutumika kujaza data baadaye au kuandika upya, na `fill_u32_be` inaweza kuandika urefu kwenye nafasi iliyohifadhiwa. `finish` hurejesha kipande kilichoandikwa.

`Reader::new(&[u8])` husoma bila kunakili. `take(n)` hurejesha kipande kilichokopwa, `take_rest` huchukua sehemu iliyobaki, `array::<N>()` hunakili safu yenye urefu uliowekwa, na `skip` husogeza mbele. `position` / `remaining` / `is_empty` hutumika kuchunguza mipaka.

### Namba kamili zenye urefu unaobadilika

`varint::encoded_len` huhesabu idadi ya baiti za LEB128; `Writer::varint` na `Reader::varint` huandika na kusoma mtawalia. Wakati wa kusimbua, usimbaji ambao si mfupi zaidi hukataliwa.

`varint::encode_quic` / `decode_quic` hushughulikia umbizo la RFC 9000 lenye kiambishi awali cha urefu cha biti mbili, `quic_len` hurejesha idadi ya baiti zinazohitajika (1, 2, 4 au 8), na `QUIC_MAX` ndiyo thamani ya juu zaidi.

### Vitendaji vya msaada

- `encode_vec` / `decode_vec`: usimbaji na usimbuaji wa vekta zenye urefu unaotanguliwa bila kikomo cha idadi ya vipengele; uwezo unaotengwa wakati wa kusimbua unadhibitiwa na baiti zilizobaki.
- `encode_slice` / `decode_vec_bounded`: kwa matumizi yanayohitaji kikomo dhahiri; wakati wa kusimbua, `max_len` na baiti zilizobaki hupunguza pamoja.
- `encode_to_vec`: huandika kwenye hifadhi mpya iliyotengwa, na ukubwa wake huongezeka mara mbili kiotomatiki ikikumbana na `BufferFull`.
- `encode_u32_framed`: huandika mara moja kama `[u32_be urefu | mzigo]`.
- `encode_vec_uninit`: huandika moja kwa moja kwenye uwezo usioanzishwa, hivyo kuepuka kujaza sifuri.
