# `ihash`-ভিত্তিক ডেটা প্যাকেট অস্পষ্টীকরণ ও ডিমাল্টিপ্লেক্সিং

`mpath-obfs` বহু-পথ ট্রান্সমিশনের জন্য হালকা স্ট্রিম অস্পষ্টীকরণ, ট্যাগ অখণ্ডতা যাচাই এবং শেয়ার্ড পোর্টে `O(1)` সেশন রুটিং প্রদান করে; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)-এর সঙ্গে মিলে এটি যেকোনো জিরো-কপি অ্যাসিঙ্ক্রোনাস লিংককে সরাসরি প্যাকেজ করতে পারে।

প্রোটোকলটি দুটি স্থির প্যাকেট হেডার প্রদান করে: `ihash` স্ট্রিম অস্পষ্টীকরণ মোডে ২০ বাইট (`wire_sid(8) | nonce(8) | tag(4)`), আর AEAD মোডে (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ৩২ বাইট (অতিরিক্ত ১৬ বাইট অথেন্টিকেশন ট্যাগসহ); উভয়ই শেয়ার্ড স্থির পোর্টে `O(1)` সেশন ডিমাল্টিপ্লেক্সিং সমর্থন করে।

## কর্মদক্ষতার তুলনা

${ ./bench/overview.md }

## ব্যবহার ও ইন্টারফেস

```rust
//! `ObfsKey`-এর ইন-প্লেস প্যাকেজিং, `O(1)` সেশন শনাক্তকরণ এবং ইন-প্লেস আনপ্যাকেজিং প্রদর্শন।

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ইন-প্লেসে প্লেইনটেক্সট অস্পষ্ট করে প্রথম ২০ বাইটে অস্পষ্টীকরণ হেডার ও যাচাইকরণ ট্যাগ লেখা
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // শেয়ার্ড পোর্ট রিইউজারকে সম্পূর্ণ সেশন অবস্থা ধারণ না করেই `O(1)` সময়ে সেশন শনাক্তকারী বের করতে দেয়
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // ট্যাগ যাচাই করে ইন-প্লেসে প্লেইনটেক্সট স্লাইস পুনরুদ্ধার
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

সম্পূর্ণ কোড দেখুন [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs)।

### `ObfsKey` ও ফ্রেম ফরম্যাট

- `ObfsKey::from_uuid(uuid)`: ১৬ বাইটের সেশন UUID থেকে সেশন রুটিং ID, ট্যাগ সিড এবং র‍্যান্ডম নম্বর সল্ট উৎপন্ন করে।
- `ObfsKey::peek_session_id(pkt)`: লোড ডিক্রিপ্ট না করেই ২০ বাইটের প্যাকেট হেডার থেকে `session_id()` পুনরুদ্ধার করে।
- `seal_in_place` / `seal_into`: `ihash` মোডে দিক-বিভেদকারী nonce, XOR কী-স্ট্রিম এবং ৩২-বিট ট্যাগ তৈরি করে; `ObfsMode`-এ AEAD সক্রিয় হলে `seal_aead_in_place`, `seal_aead256_in_place` এবং `seal_aegis_in_place`-ও প্রদান করে।
- `open_in_place` / `open_shift`: সেশন ID ও ৩২-বিট ট্যাগ যাচাই করে ইন-প্লেসে অস্পষ্টীকরণ সরায়।
- `open_in_place_table`: উপরের যাচাইয়ের সঙ্গে দিক-বিট ও একাধিক প্রেরকের রিপ্লে টেবিল যোগ করে; একই সেশনের রোমিং পথগুলোর জন্য একটি টেবিল পুনঃব্যবহারকারী সার্ভারের ক্ষেত্রে উপযুক্ত।

### `ObfsLink` লিংক প্যাকেজার

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)-এর `AsyncLink<B>` ট্রেট বাস্তবায়ন করে:

- প্রেরণ ও গ্রহণ প্রক্রিয়া কলারের ফেরত দেওয়া `OwnedBuf`-এর মধ্যেই ইন-প্লেসে সম্পন্ন ও যাচাই হয়, অতিরিক্ত হিপ বাফার বরাদ্দ করা হয় না।
- `recv_meta_bytes` সরাসরি `BytesMut`-এ ইন-প্লেসে আনপ্যাকেজ করে; GRO বিভাজনগুলো একই গ্রহণ-মেমোরি শেয়ার করে; `try_recv_mmsg` ইন-প্লেসে যাচাইয়ের পর `RxMeta::head` ও `buf_idx` ব্যবহার করে জিরো-মুভমেন্টে ডেটা পৌঁছে দেয়।
- `new_aead`, `new_aead256`, `new_aead256_shared` এবং `new_aegis` ব্যবহার করে AES-128-GCM, শেয়ার্ড রাউন্ড-কী দিক-নির্ভর AES-256-GCM অথবা AEGIS-128L সক্রিয় করা যায়; সংশ্লিষ্টভাবে `open_aead_in_place`, `open_aead256_in_place` এবং `open_aegis_in_place` প্রদান করে।
- সব কনস্ট্রাক্টর ডিফল্টতে দিক-যাচাই ও ২০৪৮-বিট স্লাইডিং রিপ্লে উইন্ডো সক্রিয় রাখে; রিপ্লে টেবিল ৮টি sender থেকে শুরু করে প্রয়োজন অনুযায়ী বাড়ে, যা সার্ভারের বহু-পথ ও নেটওয়ার্ক-পেনেট্রেশন ডিটেকশনের fan-out কভার করে। উপরের স্তরে ইতিমধ্যে একই ধরনের যাচাই করা থাকলেই শুধু `without_replay_guard` ব্যবহার করে এটি নিষ্ক্রিয় করা যায়।
- সব কনস্ট্রাক্টর `getrandom` ব্যবহার করে প্রতিটি লিংকের জন্য স্বতন্ত্র ২৩-বিট sender ID বরাদ্দ করে, যাতে একই সেশনের সহোদর পথগুলো একই nonce পুনঃব্যবহার না করে; `with_tx_ctr` শুধু নিম্ন ৪০ বিটের প্যাকেট সিকোয়েন্স ওভাররাইট করে এবং সেটি শেষ হয়ে গেলে `mpath_link::Error::NonceExhausted` ফেরত দেয়।
- অধস্তন লিংকের `send_many` ও Linux GSO-এর ব্যাচ সেন্ড ক্ষমতা পাস-থ্রু করে।

## কর্মদক্ষতা মূল্যায়নের বিস্তারিত

${ ./bench/detail.md }
