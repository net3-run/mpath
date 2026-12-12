# `ihash`-ভিত্তিক ডেটা পেকেট অস্পষ্টকৰণ আৰু ডিমাল্টিপ্লেক্সিং

`mpath-obfs`-এ মাল্টিপাথ ট্ৰান্সমিছনৰ বাবে হালকা-ওজনৰ ষ্ট্ৰীম অস্পষ্টকৰণ, টেগ অখণ্ডতা যাচাই আৰু শ্বেয়াৰ্ড প'ৰ্টত `O(1)` ছেশ্যন ৰাউটিং প্ৰদান কৰে; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)-ৰ সৈতে ব্যৱহাৰ কৰিলে যিকোনো জিৰো-কপি এছিংক্ৰনাছ লিংকক পোনপটীয়াকৈ পেকেজ কৰিব পাৰি।

প্ৰ'ট'ক'লটোৱে দুটা স্থিৰ পেকেট হেডৰ প্ৰদান কৰে: `ihash` ষ্ট্ৰীম অস্পষ্টকৰণ মোডত 20 বাইট (`wire_sid(8) | nonce(8) | tag(4)`), আৰু AEAD মোডত (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 বাইট (অতিৰিক্ত 16 বাইটৰ অথেণ্টিকেচন টেগসহ); দুয়োটাই শ্বেয়াৰ্ড স্থিৰ প'ৰ্টত `O(1)` ছেশ্যন ডিমাল্টিপ্লেক্সিং সমৰ্থন কৰে।

## কাৰ্যক্ষমতাৰ তুলনা

${ ./bench/overview.md }

## ব্যৱহাৰ আৰু ইণ্টাৰফেচ

```rust
//! `ObfsKey`-ৰ ইন-প্লেচ পেকেজিং, `O(1)` ছেশ্যন চিনাক্তকৰণ আৰু ইন-প্লেচ আনপেকেজিংৰ প্ৰদৰ্শন।

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // প্লেইনটেক্সটক ইন-প্লেচ অস্পষ্ট কৰি প্ৰথম 20 বাইটত অস্পষ্টকৰণ হেড আৰু চেকসম টেগ লিখা
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // শ্বেয়াৰ্ড প'ৰ্ট মাল্টিপ্লেক্সাৰে সম্পূৰ্ণ ছেশ্যন ষ্টেট ৰাখি নোৰখাকৈয়ে `O(1)`-ত ছেশ্যন পৰিচয় বিচাৰি উলিয়াব পাৰে
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // টেগ যাচাই কৰি ইন-প্লেচে প্লেইনটেক্সট স্লাইচ পুনৰুদ্ধাৰ কৰা
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

সম্পূৰ্ণ ক'ড [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs)-ত উপলব্ধ।

### `ObfsKey` আৰু ফ্ৰেম ফৰ্মেট

- `ObfsKey::from_uuid(uuid)`：16 বাইটৰ ছেশ্যন UUID-ৰ পৰা ছেশ্যন ৰাউটিং ID, টেগ ছিড আৰু ৰেণ্ডম নম্বৰ ছল্ট উৎপন্ন কৰে।
- `ObfsKey::peek_session_id(pkt)`：লোড ডিক্ৰিপ্ট নকৰাকৈয়ে 20 বাইটৰ পেকেট হেডৰ পৰা `session_id()` পুনৰুদ্ধাৰ কৰে।
- `seal_in_place` / `seal_into`：`ihash` মোডত দিশ-পৃথকীকৃত nonce, XOR কী-ষ্ট্ৰীম আৰু 32-বিট টেগ সৃষ্টি কৰে; `ObfsMode`-ত AEAD সক্ৰিয় হ'লে `seal_aead_in_place`, `seal_aead256_in_place` আৰু `seal_aegis_in_place`-ও প্ৰদান কৰে।
- `open_in_place` / `open_shift`：ছেশ্যন ID আৰু 32-বিট টেগ যাচাই কৰি ইন-প্লেচে অস্পষ্টকৰণ আঁতৰায়।
- `open_in_place_table`：উক্ত যাচাইৰ উপৰি দিশ-বিট আৰু একাধিক প্ৰেৰকৰ ৰিপ্লে টেবুল যোগ কৰে; একে ছেশ্যনৰ ৰোমিং পাথসমূহৰ বাবে সেৰ্ভাৰে এটা টেবুল পুনঃব্যৱহাৰ কৰাৰ ক্ষেত্ৰত উপযোগী।

### `ObfsLink` লিংক পেকেজাৰ

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)-ৰ `AsyncLink<B>` ট্ৰেট বাস্তৱায়ন কৰে:

- প্ৰেৰণ আৰু গ্ৰহণ প্ৰক্ৰিয়া কলাৰে প্ৰদান কৰা `OwnedBuf`-ৰ ভিতৰতে ইন-প্লেচে সম্পন্ন আৰু যাচাই কৰা হয়; অতিৰিক্ত হিপ বাফাৰ বণ্টন নকৰে।
- `recv_meta_bytes`-এ পোনপটীয়াকৈ `BytesMut`-ত ইন-প্লেচে আনপেকেজ কৰে; GRO বিভাজনসমূহে একে গ্ৰহণ মেমৰি শ্বেয়াৰ কৰে; `try_recv_mmsg`-এ ইন-প্লেচে যাচাই কৰাৰ পিছত `RxMeta::head` আৰু `buf_idx`-ৰ জৰিয়তে জিৰো-মুভেৰে ডেটা প্ৰেৰণ কৰে।
- `new_aead`, `new_aead256`, `new_aead256_shared` আৰু `new_aegis`-ৰ জৰিয়তে AES-128-GCM, শ্বেয়াৰ্ড ৰাউণ্ড-কী দিশযুক্ত AES-256-GCM বা AEGIS-128L সক্ৰিয় কৰিব পাৰি; সেইবোৰৰ সৈতে ক্ৰমে `open_aead_in_place`, `open_aead256_in_place` আৰু `open_aegis_in_place` প্ৰদান কৰা হয়।
- সকলো কনষ্ট্ৰাক্টৰে ডিফল্টত দিশ-যাচাই আৰু 2048-বিট স্লাইডিং ৰিপ্লে উইণ্ড' সক্ৰিয় কৰে; ৰিপ্লে টেবুল 8টা sender-ৰ পৰা প্ৰয়োজন অনুসৰি বৃদ্ধি পায়, যিয়ে সেৰ্ভাৰৰ মাল্টিপাথ আৰু নেট-পাৰিং প'ৰ্বিং ফ্যানআউট কভাৰ কৰে। ওপৰৰ স্তৰত ইতিমধ্যে একেধৰণৰ যাচাই কৰা হৈছে বুলি নিশ্চিত হ'লেহে `without_replay_guard` ব্যৱহাৰ কৰি ইয়াক নিষ্ক্ৰিয় কৰিব লাগে।
- সকলো কনষ্ট্ৰাক্টৰে `getrandom`-ৰ জৰিয়তে প্ৰতিটো লিংকৰ বাবে স্বতন্ত্ৰ 23-বিট sender ID বণ্টন কৰে, যাতে একে ছেশ্যনৰ সহযোগী পাথসমূহে একে nonce পুনঃব্যৱহাৰ নকৰে; `with_tx_ctr`-এ কেৱল নিম্ন 40 বিটৰ পেকেট ক্ৰম নম্বৰ অতিৰিক্ত কৰে, আৰু সেয়া শেষ হ'লে `mpath_link::Error::NonceExhausted` ঘূৰাই দিয়ে।
- তলৰ লিংকৰ `send_many` আৰু Linux GSO-ৰ বেচ-প্ৰেৰণ ক্ষমতা পোনপটীয়াকৈ পাৰ কৰি দিয়ে।

## কাৰ্যক্ষমতা মূল্যায়নৰ বিৱৰণী

${ ./bench/detail.md }
