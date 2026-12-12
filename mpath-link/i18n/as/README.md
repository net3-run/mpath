# ৰানটাইম ডেটা নথকা লিংক

ট্ৰান্সপ'ৰ্ট লেয়াৰৰ বাবে ছকেট বাস্তৱায়নৰ পৰা স্বতন্ত্ৰ লিংক মডেল সংজ্ঞায়িত কৰা হৈছে: `LinkAddr` / `LinkMeta`-এ ঠিকনা, MTU আৰু সামৰ্থ্য বৰ্ণনা কৰে, আৰু `AsyncLink` / `OwnedBuf`-এ মালিকানা ঘূৰাই দিয়া ধৰণৰ অচিৰসঞ্চাৰী প্ৰেৰণ-গ্ৰহণ বৰ্ণনা কৰে।

মাল্টিপাথ ইঞ্জিনে `LinkAddr` অনুসৰি লিংক বাছনি কৰে আৰু `LinkCaps` অনুসৰি বেচ প্ৰক্ৰিয়াকৰণ, GSO, ECN আৰু MTU অন্বেষণ নিৰ্ধাৰণ কৰে; আধাৰভূত প্ৰযুক্তি UDP, TCP, ৰিলে নে মেমৰি লুপবেক—সেয়া জানাৰ প্ৰয়োজন নাই।

লাইন ফৰ্মেটটো [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ৰ দ্বাৰা বাস্তৱায়িত; অচিৰসঞ্চাৰী ড্ৰাইভাৰটো [hio](https://atomgit.com/net3/hio)-ৰ সৈতে সংযোগ কৰিব পাৰি।

## ব্যৱহাৰ আৰু ইণ্টাৰফেচ

```rust
//! `LinkAddr` আৰু `LinkMeta` নিৰ্মাণ কৰি সিহঁতক প্ৰেৰণ-প্ৰতিগ্ৰহণৰ সময়ত এনক'ড আৰু ডিক'ড কৰাৰ উদাহৰণ।

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // এনক'ড কৰাৰ পিছত একে বাফাৰৰ পৰা ডিক'ড কৰিলে ঠিকনাটো সম্পূৰ্ণৰূপে পুনৰুদ্ধাৰ হ'ব লাগে
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // লিংক বাইণ্ড কৰাৰ সময়ত স্থায়ী মেটা-তথ্য এবাৰেই পূৰণ কৰা হয়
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

### `LinkAddr` আৰু `LinkMeta`

`LinkAddr`-এ একে ডিজাইন ব্যৱহাৰ কৰি বিভিন্ন লিংক ঠিকনা প্ৰকাশ কৰে: `kind`, `port_hint`, 16 বাইটৰ `ip` (IPv4-ক `::ffff:a.b.c.d` হিচাপে সংৰক্ষণ কৰা হয়) আৰু `scope_id`; ইয়াৰ স্থিৰ-দৈৰ্ঘ্যৰ এনক'ডিং হৈছে `ADDR_WIRE_LEN` বাইট।

`unspec(kind)`-এ এটা স্থান-ধাৰক ঠিকনা সৃষ্টি কৰে; `loopback_v4(port)`-এ পৰীক্ষা আৰু লুপবেক বেঞ্চমাৰ্কৰ বাবে `127.0.0.1`-ৰ IPv4 লুপবেক লিংক ঠিকনা নিৰ্মাণ কৰে; `from_socket_addr` / `from_tcp_addr`-এ `SocketAddr`-ৰ পৰা ঠিকনা নিৰ্মাণ কৰে; `to_socket_addr`-এ কেৱল UDP/TCP ঠিকনাৰ ক্ষেত্ৰতে ফলাফল ঘূৰাই দিয়ে; `is_v4_mapped`-এ IPv4 মেপিং প্ৰিফিক্স আছে নে নাই তা নিৰ্ণয় কৰে।

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip`-এ ঠিকনাটো বিশ্বজুৰি ৰুট কৰিব পৰা নে নাই তা নিৰ্ণয় কৰে; ই ব্যক্তিগত নেটৱৰ্ক খণ্ড, CGNAT, Fake-IP, লুপবেক, লিংক-ল'কেল আৰু নথিভুক্ত ঠিকনাবোৰ বাদ দিয়ে; `mpath-pubip` আৰু `mpath-doh`-এ এই নিৰ্ণয়-পদ্ধতি পুনৰ ব্যৱহাৰ কৰে।

`LinkMeta` হৈছে বাইণ্ড কৰাৰ পিছত আৰু সলনি নহ'ব পৰা বৰ্ণনা: লিংক নম্বৰ `id`, প্ৰকাৰ `kind`, সামৰ্থ্য `caps`, এটা পেকেটৰ সৰ্বোচ্চ আকাৰ `mtu`, GSO-ৰ সৰ্বাধিক সেগমেণ্ট সংখ্যা `gso_max_seg` আৰু স্থানীয় ঠিকনা `local`।

### বিকল্প IP এনক'ডিং-ডিক'ডিং

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)`-এ 1 বাইটৰ ফেমিলি টেগ (`0` / `4` / `6`) + 4/16 বাইট ঠিকনা ব্যৱহাৰ কৰি বিকল্প IPv4/IPv6 এণ্ডপইণ্ট এনক'ড কৰে; ইয়াক `bbb` আৰু `msync`-ৰ নিয়ন্ত্ৰণ-প্লেন সন্দেশত পুনৰ ব্যৱহাৰ কৰা হয়।

### `LinkKind` আৰু `LinkCaps`

`LinkKind`-এ `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` আৰু `Custom` অন্তৰ্ভুক্ত কৰে; শাখা নিৰ্ধাৰণৰ বাবে `is_udp` / `is_tcp` / `is_socket` ব্যৱহাৰ কৰা হয়।

`LinkCaps` হৈছে `u16` সামৰ্থ্য বিট:

- `BATCH_SEND` / `BATCH_RECV`: বেচ প্ৰেৰণ-গ্ৰহণ।
- `GSO` / `GRO`: প্ৰেৰণৰ সেগমেণ্ট আফ'লোড আৰু গ্ৰহণৰ এগ্ৰিগেচন।
- `ECN`: ECN টেগ পঢ়া-লিখা কৰিব পৰা।
- `IPV6`: IPv6 লিংক।
- `LOCAL_ONLY`: কেৱল স্থানীয়ভাৱে উপলব্ধ।
- `RELIABLE_STREAM`: নিৰ্ভৰযোগ্য আৰু ক্ৰমবদ্ধ স্ট্ৰীম বাহক; পেকেট-স্তৰৰ পুনৰপ্ৰেৰণ আৰু কংজেষন নিয়ন্ত্ৰণ বাদ দিয়ে।
- `MULTIPLEX_RELAY`: ৰিলে মাল্টিপ্লেক্স ফ্ৰেম ফৰ্মেট।
- `MAY_FRAGMENT`: ফ্ৰেগমেণ্ট নকৰাৰ নিশ্চয়তা নাই; ওপৰৰ দিশে MTU অন্বেষণ বাদ দিয়ে।

### `RxMeta`

গ্ৰহণ সম্পূৰ্ণ হোৱাৰ মেটা-তথ্য: `len`—কাৰ্যকৰী বাইটৰ সংখ্যা, `src`—প্ৰতিপক্ষৰ ঠিকনা, `gso_seg`—এগ্ৰিগেট কৰা সেগমেণ্টৰ সংখ্যা, `ecn`—ECN বিট, `head`—প্লেইনটেক্সটৰ আৰম্ভণি অফছেট আৰু `buf_idx`—স্লট সূচক। `plain`-এ আফ'লোড-বিহীন ডিফল্ট মান নিৰ্মাণ কৰে।

### `AsyncLink` আৰু `OwnedBuf`

`OwnedBuf` হৈছে পুল-কৰা বাফাৰৰ মালিকানা-অমূৰ্তীকৰণ: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ক্ষমতা অপৰ্যাপ্ত হ'লে `false` ঘূৰাই দিয়ে), `truncate`, `capacity`, আৰু বিকল্পভাৱে `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`। `Vec<u8>`-এ ইতিমধ্যে এই বৈশিষ্ট্য বাস্তৱায়িত কৰিছে।

`AsyncLink<B: OwnedBuf>`-এ ৰানটাইমৰ সৈতে বাইণ্ড নকৰে আৰু ইয়াৰ পৰা ঘূৰি অহা future-ত `Send` বাধ্যতামূলকতা নাথাকে:

- `meta`: `&LinkMeta` ঘূৰাই দিয়ে।
- `send_to(dst, buf)` / `recv_from(buf)`: প্ৰেৰণ-গ্ৰহণৰ পিছত বাফাৰ ঘূৰাই দিয়ে আৰু `(ফলাফল, buf)` ঘূৰাই দিয়ে।
- `recv_meta_from(buf)`: `RxMeta`-ৰ সৈতে তথ্য ঘূৰাই দিয়ে; `recv_meta_bytes`-এ পোনপটীয়াকৈ `BytesMut`-লৈ ডেটা গ্ৰহণ কৰে, আৰু অসমৰ্থিত বেকএণ্ডে `Unsupported` ঘূৰাই দিয়ে।
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: নন-ব্লকিং দ্ৰুত পথ; `None`-এ `WouldBlock` বা অসমৰ্থন সূচায়।
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: হেডাৰৰ বাবে ঠাই ৰিজাৰ্ভ কৰা, একে ঠাইতে পেকেট সিল কৰা আৰু প্ৰস্তুত কৰি ৰখা বাফাৰ প্ৰেৰণ কৰা।
