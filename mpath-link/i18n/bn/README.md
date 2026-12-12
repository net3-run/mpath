# রানটাইম ডেটাগ্রাম লিংকবিহীন

ট্রান্সপোর্ট লেয়ারের জন্য সকেট বাস্তবায়ন থেকে বিচ্ছিন্ন একটি লিংক মডেল সংজ্ঞায়িত করা হয়েছে: `LinkAddr` / `LinkMeta` ঠিকানা, MTU ও সক্ষমতা বর্ণনা করে, আর `AsyncLink` / `OwnedBuf` মালিকানা ফেরত দেওয়ার ধরনের অ্যাসিঙ্ক্রোনাস পাঠানো-নেওয়া বর্ণনা করে।

মাল্টিপাথ ইঞ্জিন `LinkAddr` অনুযায়ী লিংক নির্বাচন করে এবং `LinkCaps` অনুযায়ী ব্যাচিং, GSO, ECN ও MTU অন্বেষণ নির্ধারণ করে; অধঃস্তরে UDP, TCP, রিলে নাকি মেমোরি লুপব্যাক ব্যবহৃত হচ্ছে তা জানার প্রয়োজন নেই।

লাইন ফরম্যাটটি [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) দ্বারা বাস্তবায়িত হয়েছে; অ্যাসিঙ্ক্রোনাস ড্রাইভারটি [hio](https://atomgit.com/net3/hio)-এর সঙ্গে সংযুক্ত করা যায়।

## ব্যবহার ও ইন্টারফেস

```rust
//! `LinkAddr` ও `LinkMeta` তৈরি এবং দুদিকে এনকোড-ডিকোড করার উদাহরণ।

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // এনকোড করার পর একই বাফার থেকে ডিকোড করলে ঠিকানাটি সম্পূর্ণ পুনরুদ্ধার হওয়া উচিত
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // লিংক বাইন্ড করার সময় স্থির মেটা-তথ্য একবারে পূরণ করুন
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` ও `LinkMeta`

`LinkAddr` একটি অভিন্ন লেআউট ব্যবহার করে বিভিন্ন লিংক ঠিকানা উপস্থাপন করে: `kind`, `port_hint`, 16-বাইট `ip` (IPv4 হলে `::ffff:a.b.c.d` হিসেবে সংরক্ষিত) এবং `scope_id`; এর স্থির-দৈর্ঘ্য এনকোডিংয়ের দৈর্ঘ্য `ADDR_WIRE_LEN` বাইট।

`unspec(kind)` একটি প্লেসহোল্ডার ঠিকানা তৈরি করে; `loopback_v4(port)` পরীক্ষা ও লুপব্যাক বেঞ্চমার্কের জন্য `127.0.0.1`-এর IPv4 লুপব্যাক লিংক ঠিকানা তৈরি করে; `from_socket_addr` / `from_tcp_addr` `SocketAddr` থেকে ঠিকানা তৈরি করে; `to_socket_addr` শুধু UDP/TCP ঠিকানার ক্ষেত্রে ফলাফল ফেরত দেয়; `is_v4_mapped` IPv4 ম্যাপিং প্রিফিক্স আছে কি না তা নির্ণয় করে।

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ঠিকানাটি বিশ্বজুড়ে রুটযোগ্য কি না তা নির্ণয় করে এবং ব্যক্তিগত নেটওয়ার্ক সেগমেন্ট, CGNAT, Fake-IP, লুপব্যাক, লিংক-লোকাল ও নথিভুক্ত ঠিকানা বাদ দেয়; `mpath-pubip` ও `mpath-doh` এই নির্ণয়ব্যবস্থাই পুনঃব্যবহার করে।

`LinkMeta` হলো বাইন্ড করার পর আর পরিবর্তিত না হওয়া বিবরণী: লিংক আইডি `id`, ধরন `kind`, সক্ষমতা `caps`, একটি প্যাকেটের সর্বোচ্চ আকার `mtu`, GSO-এর সর্বোচ্চ সেগমেন্ট সংখ্যা `gso_max_seg` এবং স্থানীয় ঠিকানা `local`।

### বিকল্প IP এনকোডিং-ডিকোডিং

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1-বাইট ফ্যামিলি ট্যাগ (`0` / `4` / `6`) + 4/16 বাইট ঠিকানা এনকোডিং ব্যবহার করে বিকল্প IPv4/IPv6 এন্ডপয়েন্ট উপস্থাপন করে; এটি `bbb` ও `msync`-এর নিয়ন্ত্রণ-প্লেন সংবাদে পুনঃব্যবহারের জন্য।

### `LinkKind` ও `LinkCaps`

`LinkKind`-এ `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` এবং `Custom` অন্তর্ভুক্ত; শাখা নির্ধারণের জন্য `is_udp` / `is_tcp` / `is_socket` ব্যবহার করা যায়।

`LinkCaps` হলো একটি `u16` সক্ষমতা বিট:

- `BATCH_SEND` / `BATCH_RECV`: ব্যাচে পাঠানো-নেওয়া।
- `GSO` / `GRO`: পাঠানোর সময় সেগমেন্ট অফলোডিং এবং নেওয়ার সময় সেগমেন্ট একত্রীকরণ।
- `ECN`: ECN ট্যাগ পড়া ও লেখা সম্ভব।
- `IPV6`: IPv6 লিংক।
- `LOCAL_ONLY`: শুধু স্থানীয়ভাবে ব্যবহারযোগ্য।
- `RELIABLE_STREAM`: নির্ভরযোগ্য ও ক্রমবদ্ধ স্ট্রিম বাহক; প্যাকেট-স্তরের পুনঃপ্রেরণ ও কনজেশন নিয়ন্ত্রণ বাদ দেয়।
- `MULTIPLEX_RELAY`: রিলে মাল্টিপ্লেক্সিং ফ্রেম ফরম্যাট।
- `MAY_FRAGMENT`: ফ্র্যাগমেন্টবিহীন থাকার নিশ্চয়তা নেই; উপরের দিকে MTU অন্বেষণ বাদ দেয়।

### `RxMeta`

নেওয়া সম্পন্ন হওয়ার মেটা-তথ্য: `len` বৈধ বাইটের সংখ্যা, `src` প্রতিপক্ষের ঠিকানা, `gso_seg` একত্রীকৃত সেগমেন্টের সংখ্যা, `ecn` ECN বিট, `head` প্লেইনটেক্সটের শুরুর অফসেট এবং `buf_idx` স্লট ইনডেক্স। `plain` অ-অফলোড তথ্যবিহীন ডিফল্ট মান তৈরি করে।

### `AsyncLink` ও `OwnedBuf`

`OwnedBuf` হলো পুল করা বাফারের মালিকানা-অমূর্ততা: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ক্ষমতা অপর্যাপ্ত হলে `false` ফেরত দেয়), `truncate`, `capacity`, এবং বিকল্পভাবে `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`। `Vec<u8>` ইতিমধ্যেই এই বৈশিষ্ট্য বাস্তবায়ন করেছে।

`AsyncLink<B: OwnedBuf>` রানটাইমের সঙ্গে বাঁধা নেই এবং এর ফেরত দেওয়া future-এ `Send` বাধ্যবাধকতা থাকে না:

- `meta`: `&LinkMeta` ফেরত দেয়।
- `send_to(dst, buf)` / `recv_from(buf)`: পাঠানো-নেওয়ার পর বাফার ফেরত দেয় এবং `(ফলাফল, buf)` ফেরত দেয়।
- `recv_meta_from(buf)`: `RxMeta`-সহ তথ্য ফেরত দেয়; `recv_meta_bytes` সরাসরি `BytesMut`-এ ডেটা নেয়, যা সমর্থন না করা ব্যাকএন্ড `Unsupported` ফেরত দেয়।
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: নন-ব্লকিং দ্রুত পথ; `None` মান `WouldBlock` বা অসমর্থন নির্দেশ করে।
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: হেডারের জন্য জায়গা সংরক্ষণ, ইন-প্লেস এনক্যাপসুলেশন এবং প্রস্তুত বাফার পাঠানো।
