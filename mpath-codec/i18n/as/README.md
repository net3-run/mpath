# হালকা বাইনেৰী এনকোডিং/ডিকোডিং

`mpath-codec` টি ট্ৰেন্সমিছন প্ৰ'ট'কেলৰ বাবে হস্তলিখিত big-endian codec প্ৰিমিটিভ প্ৰদান কৰে: নিৰ্দিষ্ট-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা, মানক LEB128 চলন্ত-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা, RFC 9000 QUIC দু-বিট প্ৰ'ফিক্স চলন্ত-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা, আৰু zero-copy slice সমৰ্থনকাৰী `Reader`।

`Encode` / `Decode` ট্ৰেটৰ জৰিয়তে কস্টম টাইপ সংযোগ কৰা হয়, ছেৰিযালাইজেছন ফ্ৰেমৱৰ্কত নিৰ্ভৰ নকৰা, আৰু মধ্যৱৰ্তী buffer বীজ্ঞাপন কৰা নহয়।

## ব্যৱহাৰ আৰু ইণ্টাৰফেছ

```rust
//! Writer/Reader round-trip এনকোড-ডিকোড আৰু QUIC চলন্ত-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যাৰ প্ৰদৰ্শন।

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // মানক LEB128 চলন্ত-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা আৰু স্ট্ৰিং লিখা
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // একেই buffer ৰ পৰা zero-copy পঢ়ি অনা
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC দু-বিট প্ৰ'ফিক্স চলন্ত-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` আৰু `Decode`

`Encode::encode(&self, w: &mut Writer)` কলৰ বৰ্তা buffer-ত লিখে; `Decode::decode(&mut Reader)` slice ৰ পৰা পঢ়ে।

নিৰ্দিষ্ট-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` আৰু টাইপল'বৰ বাবে ইলেক্সন কৰা হৈছে। বাইট স্ট্ৰিং আৰু স্ট্ৰিংৰ পূৰ্বে LEB128 দৈৰ্ঘ্য থাকে; `Option` ৰ বাবে `0` / `1` চিহ্ন; অখণ্ড সংখ্যা সদায় big-endian।

`decode_exact` গোটেই slice টি decode কৰে আৰু পিছত থকা বাইট প্ৰত্যাখ্যান কৰে। `bytes` feature সচল কৰাৰ পিছত `Bytes` অতিৰিক্তভাৱে সমৰ্থিত।

### `Writer` আৰু `Reader`

`Writer::new(&mut [u8])` স্থিৰ buffer ৰ পৰা লিখে, সীমা অতিক্ৰমিলে `BufferFull` ঘূৰাই দিয়ে; `position` / `rewind` পুনৰ লিখা বা মেলি লিখাৰ বাবে, `fill_u32_be` সংৰক্ষিত স্থানত দৈৰ্ঘ্য পূৰণ কৰিব পাৰে। `finish` লিখা slice টি ঘূৰাই দিয়ে।

`Reader::new(&[u8])` zero-copy পঢ়ে। `take(n)` loaned slice ঘূৰাই দিয়ে, `take_rest` বাকী অংশ লয়, `array::<N>()` নিৰ্দিষ্ট-দৈৰ্ঘ্যৰ অ'ৰে copy কৰে, `skip` আগবাঢ়ে। `position` / `remaining` / `is_empty` সীমা নিৰ্ণয়ৰ বাবে।

### চলন্ত-দৈৰ্ঘ্যৰ অখণ্ড সংখ্যা

`varint::encoded_len` LEB128 বাইট সংখ্যা গণনা কৰে; `Writer::varint` আৰু `Reader::varint` লিখে-পঢ়ে, decode ৰ সময়ত non-canonical encoding প্ৰত্যাখ্যান কৰা হয়।

`varint::encode_quic` / `decode_quic` RFC 9000 ৰ দু-বিট দৈৰ্ঘ্য প্ৰ'ফিক্স ফৰ্মেট হণ্ডেল কৰে, `quic_len` প্ৰয়োজনীয় বাইট সংখ্যা ঘূৰাই দিয়ে (1, 2, 4 বা 8), `QUIC_MAX` সৰ্বাধিক মান।

### সহকাৰী ফাংছন

- `encode_vec` / `decode_vec`: সংখ্যাৰ কোনো সীমা নথকা prefixed vector encode/decode; decode ৰ capacity বাকী বাইটৰ দ্বাৰা সীমাবদ্ধ।
- `encode_slice` / `decode_vec_bounded`: স্পষ্ট সীমা প্ৰয়োজনীয় পৰিস্থিতি, decode `max_len` আৰু বাকী বাইটৰ দ্বাৰা সমসাময়িকভাৱে সীমাবদ্ধ।
- `encode_to_vec`: নতুনকৈ বীজ্ঞাপিত buffer-ত লিখে, `BufferFull` দেখা দিলে স্বয়ংক্ৰিয়ভাৱে দ্বিগুণ কৰে।
- `encode_u32_framed`: এতিয়া `[u32_be দৈৰ্ঘ্য | পেইল'ড]` লিখে।
- `encode_vec_uninit`: প্ৰাকৃতভাৱে অ-আৰম্ভণি capacity-ত লিখে, zeroing এৰাই থাকে।
