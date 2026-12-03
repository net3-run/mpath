# ការកូដិងដេកូដបីនេរីទម្ងន់ស្រាល

`mpath-codec` ផ្តល់ដូរមូលដ្ឋានសម្រាប់កូដិងដេកូដ big-endian សរសេរដោយដៃសម្រាប់ព្យាយាមបញ្ជូន៖ ចំនួនគត់ប្រវែងថេរ, ចំនួនគត់ប្រវែងផ្លាស់ LEB128 កាណូនិក, ចំនួនគត់ប្រវែងផ្លាស់ខ្លីពីរ bit សម្រាប់ RFC 9000 QUIC, ព្រមទាំង `Reader` ដែលអាច slice ដោយគ្មានការចម្លង។

តាមរយៈ លក្ខណៈ `Encode` / `Decode` ដើម្បីភ្ជាប់ប្រភេទដែលកំណត់ខ្លួនឯង, មិនពឹងផ្អែកលើក្របកសេរីយ៉ាស, ហើយមិនបែងចែក buffer មធ្យមទេ។

## ការប្រើប្រាស់ និង ចំណង

```rust
//! បង្ហាញការកូដិងដេកូដ round-trip របស់ Writer/Reader និង ចំនួនគត់ប្រវែងផ្លាស់ QUIC។

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // សរសេរចំនួនគត់ប្រវែងផ្លាស់ LEB128 កាណូនិក និង អត្ថបទ
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // អានត្រឡប់ពី buffer តែមួយដោយគ្មានការចម្លង
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // ចំនួនគត់ប្រវែងផ្លាស់ខ្លីពីរ bit សម្រាប់ RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` និង `Decode`

`Encode::encode(&self, w: &mut Writer)` សរសេរទៅកាន់ buffer របស់អ្នកហៅ; `Decode::decode(&mut Reader)` អានពី slice។

បានអនុវត្តសម្រាប់ចំនួនគត់ប្រវែងថេរ, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` និង tuple ពីរធាតុ។ ខ្នាត byte និង អត្ថបទមាន LEB128 ប្រវែងនៅខាងមុខ; `Option` កំណត់ដោយ `0` / `1`; ចំនួនគត់ទាំងអស់ big-endian។

`decode_exact` ដេកូដ slice ពេញមួយ និង បដិសេdh byte ដែលនៅសល់។ បើបានបើក លក្ខណៈ `bytes` នឹងមានការគាំទ្របន្ថែមសម្រាប់ `Bytes`។

### `Writer` និង `Reader`

`Writer::new(&mut [u8])` សរសេរពី buffer ថេរ, លើស out-of-bounds ត្រឡប់មក `BufferFull`; `position` / `rewind` សម្រាប់សរសេរត្រឡប់ឬសរសេរឡើងវិញ, `fill_u32_be` អាចបំពេញប្រវែងនៅទីតាំងដែលបានកក់ទុក។ `finish` ត្រឡប់ slice ដែលបានសរសេររួច។

`Reader::new(&[u8])` អានដោយគ្មានការចម្លង។ `take(n)` ត្រឡប់ slice ដែលបានខ្ចី, `take_rest` យកផ្នែកដែលនៅសល់, `array::<N>()` ចម្លងអារេប្រវែងថេរ, `skip` រត់ទៅមុខ។ `position` / `remaining` / `is_empty` សម្រាប់កំណត់ព្រំដែន។

### ចំនួនគត់ប្រវែងផ្លាស់

`varint::encoded_len` គណនាចំនួន byte នៃ LEB128; `Writer::varint` ជាមួយ `Reader::varint` សរសេរ និង អាន, ការដេកូដបដិសេdh ការកូដដែលមិនមែនខ្លីបំផ្លាង។

`varint::encode_quic` / `decode_quic` ដំណើរការទម្រង់ខ្លីប្រវែងពីរ bit នៃ RFC 9000, `quic_len` ត្រឡប់ចំនួន byte ដែលត្រូវការ (1, 2, 4 ឬ 8), `QUIC_MAX` ជាតម្លៃអតិបរមា។

### អនុគមន៍ជំនួយ

- `encode_vec` / `decode_vec`: កូដិងដេកូដ vector ដែលមានខ្លី ដោយគ្មានដែនកំណត់ចំនួន; មាឌក្នុងការដេកូដកំណត់ដោយ byte ដែលនៅសល់។
- `encode_slice` / `decode_vec_bounded`: សម្រាប់ករណីដែលត្រូវការដែនកំណត់ដាក់ច្បាស់, ការដេកូដកំណត់ដោយ `max_len` ហើយ byte ដែលនៅសល់។
- `encode_to_vec`: សរសេរទៅកាន់ buffer ដែលបានកំណត់ថ្មី, ជួប `BufferFull` នឹងគណនាដ៏ដោយស្វ័យប្រវែង។
- `encode_u32_framed`: សរសេរម្តងមួយ `[u32_be ប្រវែង | ទិន្នន័យ]`។
- `encode_vec_uninit`: សរសេរផ្ទាល់លើ capacity ដែលមិនទាន់បាន initialize, ជៀសវាងការបំពេញ 0។
