# ချွန်သက် ဘီနာရီ codec

`mpath-codec` သည် ပေးပို့ ပရိုတိုကိုလ်များအတွက် ခဲသီးသန့်ရေး big-endian codec မူလနည်းလမ်းများကို ပံ့ပိုးပေးသည် - ငါးနစ်သုံးသပ်ကိန်းဂဏိန်းများ၊ စံသတ်မှတ် LEB128 ပြောင်းလဲအရွယ်ကိန်းဂဏိန်းများ၊ RFC 9000 QUIC နှစ်ဘစ်အလွန် ပြောင်းလဲအရွယ်ကိန်းဂဏိန်းများ၊ zero-copy slice နိုင်သော `Reader` ဖို

`Encode` / `Decode` trait မှတစ်ဆင့် ခဲသီးသန့်အမျိုးအစားများကို နိရုတ်နိုင်ပြီး၊ serialization framework ပေါ်မူတည်ခြင်းမရှိ၊ အလယ်အလတ် buffer မဝင်လိုက်ပါ။

## အသုံးပြုနည်းနှင့် ဖြန့်ဝေမှု

```rust
//! Writer/Reader round-trip codec နှင့် QUIC ပြောင်းလဲအရွယ်ကိန်းဂဏိန်း demo။

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // စံသတ်မှတ် LEB128 ပြောင်းလဲအရွယ်ကိန်းဂဏိန်းနှင့် string ရေး
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // buffer เดียวထဲမှ zero-copy ဖြင့် ပြန်ဖတ်
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC နှစ်ဘစ်အလွန် ပြောင်းလဲအရွယ်ကိန်းဂဏိန်း
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` နှင့် `Decode`

`Encode::encode(&self, w: &mut Writer)` သည် caller buffer ထဲကို ရေးပြီး၊ `Decode::decode(&mut Reader)` သည် slice မှ ဖတ်သည်။

ငါးနစ်သုံးသပ်ကိန်းဂဏိန်းများ၊ `bool`၊ `&str` / `String`၊ `&[u8]` / `Vec<u8>`၊ `[u8; N]`၊ `Option<T>` နှင့် tuple အတွက် implement ခဲ့ပြီ။ Byte string နှင့် string အတွက် LEB128 အရှည်ကို အလွန်ထည့်ထားပြီး၊ `Option` ကို `0` / `1` ဖြင့် ကိုယ်စားပြု၊ ကိန်းဂဏိန်းအားလုံးသည် big-endian ဖြစ်သည်။

`decode_exact` သည် slice အကုန်လုံးကို decode ချပြီး trailing byte များကို ငြင်းပယ်သည်။ `bytes` feature ဖွင့်ပါက `Bytes` ကို အပေါ်တင်ထောက်ပံ့သည်။

### `Writer` နှင့် `Reader`

`Writer::new(&mut [u8])` သည် fixed buffer ထဲတွင် ရေးပြီး၊ limit ကျော်လွန်ပါက `BufferFull` ပြန်လှည့်သည်။ `position` / `rewind` ကို backfill သို့ rewrite အတွက် သုံးပြီး၊ `fill_u32_be` ဖြင့် reserve လိုက်သော position ထဲတွင် အရှည်ကို ပြန်ဖြည့်ရေးနိုင်သည်။ `finish` သည် ရေးပြီးသား slice ကို ပြန်လှည့်သည်။

`Reader::new(&[u8])` သည် zero-copy ဖြင့် ဖတ်သည်။ `take(n)` ကို borrowed slice ပြန်လှည့်ပြီး၊ `take_rest` သည် ကျန်သောအပိုင်းကို လှယ်သည်၊ `array::<N>()` ကို fixed-length array ကို copy ပြီး၊ `skip` ကို ရှေ့သို့ ရွှေ့သည်။ `position` / `remaining` / `is_empty` ကို boundary check အတွက် သုံးသည်။

### ပြောင်းလဲအရွယ်ကိန်းဂဏိန်းများ

`varint::encoded_len` သည် LEB128 byte count ကို တွက်ချက်ပြီး၊ `Writer::varint` နှင့် `Reader::varint` ကို ရေးဖတ်၊ decode သည် non-minimal encoding ကို ငြင်းပယ်သည်။

`varint::encode_quic` / `decode_quic` သည် RFC 9000 ၏ နှစ်ဘစ် အရှည်အလွန် format ကို process လုပ်ပြီး၊ `quic_len` သည် လိုအပ်သော byte count (1, 2, 4 သို့ 8) ကို ပြန်လှည့်၊ `QUIC_MAX` သည် အမြင့်ဆုံးတန်ဖိုးဖြစ်သည်။

### ညီမျှ လုပ်ဆောင်ချက်များ

- `encode_vec` / `decode_vec` - အရေအတွက်အကန့်အသတ်မရှိ prefixed vector codec; decode capacity ကို ကျန်သော byte များဖြင့် ကန့်သတ်ထားသည်။
- `encode_slice` / `decode_vec_bounded` - ပုံရသော upper limit လိုအပ်သော scenario များတွင်၊ decode သည် `max_len` နှင့် ကျန်သော byte များနှစ်ခုလုံးဖြင့် ကန့်သတ်သည်။
- `encode_to_vec` - အသစ်ဝင်လိုက် buffer ထဲကို ရေး၊ `BufferFull` ပြန်လှည့်ပါက auto-double လုပ်သည်။
- `encode_u32_framed` - အကြိမ်တစ်ရိုးတွင် `[u32_be အရှည် | payload]` ကို ရေးသည်။
- `encode_vec_uninit` - uninitialized capacity ပေါ်တွင် တိုက်ရိုက်ရေးပြီး၊ zeroing ကို ရှောင်ရှားသည်။
