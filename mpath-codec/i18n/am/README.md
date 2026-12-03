# ቀላል ባይነሪ ኮድ-ዲኮድ

`mpath-codec` የንግግር ፕሮቶኮሉ ለመተግበር በእጅ የተጻፈ ቢግ-ኤንዲያን ኮድ/ዲኮድ መሰረታዊ ዘዴዎች ይሰጣል፡ ቋሚ ርዝመት ኢንቲጀሮች፣ ደረጃዊ LEB128 ተለዋዋጭ ርዝመት ኢንቲጀር፣ RFC 9000 QUIC ሁለት-ብሊት ፊት-ግቤት ተለዋዋጭ ርዝመት ኢንቲጀር፣ እና ዜሮ-ኮፒ ቅንጅት ማቅረብ የሚችል `Reader`።

በ `Encode` / `Decode` ትሬት የራስ-ህሉ ገጣጥሞችን ያገኛሉ፣ ለሲሪያላዜሽን ፍሬምዋርክ ግዴታ የለም፣ መካከለኛ ቡፈርም አይመደብም።

## መጠቀም እና መተግበሪያ

```rust
//! Writer/Reader ግብር-መግብር ኮድ/ዲኮድ እና QUIC ተለዋዋጭ ርዝመት ኢንቲጀር ማሳያ።

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // ደረጃዊ LEB128 ተለዋዋጭ ርዝመት ኢንቲጀር እና ግጥም ማስገባት
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // ከተመሳሳይ ቡፈር ዜሮ-ኮፒ በመጠቀም መንበብ
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC ሁለት-ብሊት ፊት-ግቤት ተለዋዋጭ ርዝመት ኢንቲጀር
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` እና `Decode`

`Encode::encode(&self, w: &mut Writer)` የሚተጠበቀውን ቡፈር ይጽፋል፤ `Decode::decode(&mut Reader)` ከቅንጅት ይነባል።

ለቋሚ ርዝመት ኢንቲጀሮች፣ `bool`፣ `&str` / `String`፣ `&[u8]` / `Vec<u8>`፣ `[u8; N]`፣ `Option<T>` እና ባይ-ጥን ትግባቶች ተግባሯል። ባይት-ስትሪንግ እና ግጥም ከፊታቸው LEB128 ርዝመት ይዘውራል፤ `Option` በ `0` / `1` ይገለጻል፤ ኢንቲጀሮች ሁልጊዜ ቢግ-ኤንዲያን ይሁኑ።

`decode_exact` ሙሉ ቅንጅትን ይዲኮድ ሲያደርግ ባህሪያዊ ባይቶችን ያስወግዳል። `bytes` ባህሪ ሲነቁ ተጨማሪ `Bytes` ይደገፋል።

### `Writer` እና `Reader`

`Writer::new(&mut [u8])` ከቋሚ ቡፈር ይጽፋል፣ ውሸት ከተገጣ ሲገባ `BufferFull` ይመልሳል፤ `position` / `rewind` ለመልቀቅ ወይም ማሻሻል ይጠቀማሉ፣ `fill_u32_be` በማዘጋጀት ቦታ ርዝመት ማሳያ ያጣርታል። `finish` የተጻፈውን ቅንጅት ይመልሳል።

`Reader::new(&[u8])` ዜሮ-ኮፒ በመጠቀም ይነባል። `take(n)` የተያዘ ቅንጅት ይመልሳል፣ `take_rest` የባቂውን ይወስዳል፣ `array::<N>()` ቋሚ ርዝመት ኣራይ ይቅራበታል፣ `skip` ይጓዛል። `position` / `remaining` / `is_empty` ለዶብ ፍሊጋት ይጠቀማሉ።

### ተለዋዋጭ ርዝመት ኢንቲጀር

`varint::encoded_len` የ LEB128 ባይቶችን ማስገኝ ያሰላል፤ `Writer::varint` እና `Reader::varint` ለጽሜት/መነብብ ይጠቀማሉ፣ ዲኮዲንግ ከተረፈ አይደለም የሚለውን ያስወግዳል።

`varint::encode_quic` / `decode_quic` የ RFC 9000 ሁለት-ብሊት ርዝመት ፊት-ግቤት ቅርጽን ያደለዳሉ፣ `quic_len` የሚያስፈልጉ ባይቶችን ይመልሳል (1፣ 2፣ 4 ወይም 8)፣ `QUIC_MAX` ወሰን ከፍተኛ ነው።

### ረጋጫ ፋንክሽኖች

- `encode_vec` / `decode_vec`፡ ቁጥር ውሸት የሌለው ከፊት ርዝመት ያለው ቬክተር ኮድ/ዲኮድ፤ ዲኮዲንግ ብቁነት ከባቂ ባይቶች ጋር ይገደበናል።
- `encode_slice` / `decode_vec_bounded`፡ አካባቢያዊ ውሸት የሚፈልጉ ሁኔታዎች፣ ዲኮዲንግ በ `max_len` እና ባቂ ባይቶች በአብ ስጋ ይገደበናል።
- `encode_to_vec`፡ ወደ አዲስ የተመደበ ቡፈር ይጽፋል፣ `BufferFull` ሲገጥም በራስ-ህሉ ሁለት እጥፍ ይላቅጣል።
- `encode_u32_framed`፡ በአንድ ጊዜ `[u32_be ርዝመት | ማህበራዊ]` ይጽፋል።
- `encode_vec_uninit`፡ በቀጥታ ላይ ያልተጀመረ ብቁነት ላይ ይጽፋል፣ ዜሮ ማጣጣም ያስወግዳል።
