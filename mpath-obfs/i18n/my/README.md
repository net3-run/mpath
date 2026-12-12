# `ihash` ကို အခြေခံသော ပက်ကက် မှန်းစေခြင်းနှင့် ခြားဝပ်ခြင်း

`mpath-obfs` သည် များကြောင်း ပို့လွှတ်မှုအတွက် ပေါ့ပါးသော စီးကြောင်း မှန်းစေခြင်း၊ tag တစ်ဆစ်စစ်ဆေးခြင်း နှင့် မျှဝေ port တွင် `O(1)` session လမ်းကြောင်း သတ်မှတ်ခြင်းကို ပေးသည်။ [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) နှင့် ပေါင်းစပ်လျှင် zero-copy async link ခုန့်တိုင်းကို တိုက်ရိုက် မိတ်ဆက်နိုင်သည်။

ပရော်တိုးကယ်သည် fixed packet header နှစ်မျိုး ပေးသည်။ `ihash` စီးကြောင်း မှန်းစေ mode သည် 20 byte ဖြစ်ပြီး (`wire_sid(8) | nonce(8) | tag(4)`)၊ AEAD mode (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) သည် 32 byte (16 byte authentication tag ထပ်ပါဝင်သော) ဖြစ်သည်။ မျှဝေ fixed port အောက်တွင် `O(1)` session ခြားဝပ်ခြင်းကို နှစ်ခုလုံး အောက်ခံနိုင်သည်။

## အလုပ်ရန်နှုန်း နှိုင်းယှဉ်ချက်

${ ./bench/overview.md }

## အသုံးပြုခြင်းနှင့် အပြင်ဘက် interface

```rust
//! `ObfsKey` ဖြင့် တစ်နေရာတည်းတွင် packet မိတ်ဆက်ခြင်း၊ `O(1)` session အမှတ်အသားခြင်း နှင့် တစ်နေရာတည်းတွင် packet ဖွင့်ရှင်းခြင်းကို ကိုယ်စားပြုသည်။

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // တစ်နေရာတည်းတွင် plaintext ကို မှန်းစေပြီး ရှေ့ 20 byte တွင် မှန်းစေ header နှင့် tag ကို မှတ်သားသည်
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // မျှဝေ port ပြန်အသုံးပြုသူသည် session အခြေအနေ ပြည့်စုံစွာ မဖိုက်ဘဲ `O(1)` ဖြင့် session ID ကို ဆွဲယူနိုင်သည်
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // tag ကို စစ်ဆေးပြီး တစ်နေရာတည်းတွင် plaintext slice ကို ပြန်လည်ရရှိသည်
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

ပြည့်စုံသော code ကို [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) တွင် ကြည့်နိုင်သည်။

### `ObfsKey` နှင့် frame format

- `ObfsKey::from_uuid(uuid)` - 16 byte session UUID မှ session လမ်းကြောင်း ID၊ tag seed နှင့် random salt ကို ထုတ်ယူသည်။
- `ObfsKey::peek_session_id(pkt)` - 20 byte packet header မှ payload decrypt မလုပ်ဘဲ `session_id()` ကို ပြန်လည်ရရှိသည်။
- `seal_in_place` / `seal_into` - `ihash` mode တွင် ဦးခေါင်းဖက် nonce၊ XOR key stream နှင့် 32-bit tag ကို ထုတ်လုပ်သည်။ `ObfsMode` တွင် AEAD ဖွင့်လျှင် `seal_aead_in_place`၊ `seal_aead256_in_place` နှင့် `seal_aegis_in_place` ကို ထပ်ဆောင်းပေးသည်။
- `open_in_place` / `open_shift` - session ID နှင့် 32-bit tag ကို စစ်ဆေးပြီး တစ်နေရာတည်းတွင် မှန်းစေမှုကို ဖြုတ်ချသည်။
- `open_in_place_table` - အထက်ပါ စစ်ဆေးမှုထက် ဦးခေါင်းဖက် bit နှင့် များ sender replay table ထပ်ထည့်ထားသည်။ server အတွက် တစ်ခုတည်းသော session ၏ မကြောင်းများအတွက် table တစ်ကွက်ကို ပြန်အသုံးပြုနိုင်သည်။

### `ObfsLink` link ပြောင်းအုပ်

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ၏ `AsyncLink<B>` trait ကို အလုပ်လုပ်သည် -

- လက်ခံ-ပေးပို့ စွက်ပြောင်းလုပ်ငန်းစဉ်ကို caller က ပြန်သတ်ပေးသော `OwnedBuf` ထဲတွင် တစ်နေရာတည်းဖြင့် ဆောင်ရွက်ပြီး စစ်ဆေးသည်။ heap buffer ထပ်မံ အပ်နှံခြင်းမရှိ။
- `recv_meta_bytes` သည် `BytesMut` တွင် တိုက်ရိုက် တစ်နေရာတည်းဖြင့် packet ဖွင့်ရှင်းသည်။ GRO segmentation များသည် receive memory တစ်ခုတည်းကို မျှဝေသည်။ `try_recv_mmsg` သည် တစ်နေရာတည်းတွင် စစ်ဆေးပြီး `RxMeta::head` နှင့် `buf_idx` ဖြင့် zero-copy delivery ပြုလုပ်သည်။
- `new_aead`၊ `new_aead256`၊ `new_aead256_shared` နှင့် `new_aegis` တွင် AES-128-GCM၊ မျှဝေ round key သုံး ဦးခေါင်းဖက် ဖြင့်သတ်မှတ်သော AES-256-GCM သို့မဟုတ် AEGIS-128L ကို ဖွင့်နိုင်သည်။ သက်ဆိုင်ရာ `open_aead_in_place`၊ `open_aead256_in_place` နှင့် `open_aegis_in_place` ကိုပါ ပေးသည်။
- constructor များအားလုံးသည် ဦးခေါင်းဖက် စစ်ဆေးမှုနှင့် 2048-bit sliding replay window ကို default ဖြင့် ဖွင့်ထားသည်။ replay table သည် sender ၈ ကနေ စတင်ပြီး လိုသလောက် တိုးလာသည်။ server ၏ များကြောင်းနှင့် hole-punching probe fanout ကို ကွယ်ဆွတ်သည်။ upper layer တွင် တူညီသော စစ်ဆေးမှုပြုပြီးမှသာ `without_replay_guard` ဖြင့် ပိတ်နိုင်သည်။
- constructor များအားလုံးသည် `getrandom` ဖြင့် link တစ်ခုတစ်ခုအတွက် 23-bit sender ID ကို သီးသန့် ချထားသည်။ တစ်ခုတည်းသော session ၏ ဆွေးနွေးမကြောင်းများသည် nonce ကို ပြန်အသုံးမပြုရအောင် ဖြစ်စေသည်။ `with_tx_ctr` သည် low 40-bit packet sequence number ကိုသာ override လုပ်သည်။ ကုန်ဆုံးလျှင် `mpath_link::Error::NonceExhausted` ကို ပြန်လွှတ်သည်။
- အောက်ခြေ link ၏ `send_many` နှင့် Linux GSO batch send ကို တိုက်ရိုက် ကူးအောင်သွင်းသည်။

## အလုပ်ရန်နှုန်း ဆန်းစစ်ချက် အသေးစိတ်

${ ./bench/detail.md }
