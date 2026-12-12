# Runtime မပါဝင်သော datagram လင့်ခ်

Transport layer အတွက် socket implementation နှင့် decouple လုပ်ထားသော link model ကို သတ်မှတ်သည်။ `LinkAddr` / `LinkMeta` တို့က address၊ MTU နှင့် capability များကို ဖော်ပြပြီး `AsyncLink` / `OwnedBuf` တို့က ownership-return style async send/receive ကို ဖော်ပြသည်။

Multi-path engine သည် `LinkAddr` အရ link ကို ရွေးချယ်ပြီး `LinkCaps` အရ batch processing၊ GSO၊ ECN နှင့် MTU discovery ကို ဆုံးဖြတ်သည်။ Underlying တွင် UDP၊ TCP၊ relay သို့မဟုတ် memory loopback ဖြစ်ကြောင်း သိရန် မလိုပေ။

Wire format ကို [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ဖြင့် အကောင်အထည်ဖော်ထားသည်။ Async driver ကို [hio](https://atomgit.com/net3/hio) နှင့် ချိတ်ဆက်နိုင်သည်။

## အသုံးပြုမှုနှင့် interface

```rust
//! `LinkAddr` နှင့် `LinkMeta` တို့ကို တည်ဆောက်ကာ round-trip encode/decode လုပ်ခြင်းကို ပြသထားသည်။

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // encode ပြီးနောက် တစ်ခုတည်းသော buffer မှ decode လုပ်သောအခါ address ကို လုံးဝပြန်လည်ရရှိရမည်
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Link ကို bind လုပ်သည့်အခါ static metadata များကို တစ်ကြိမ်တည်း ဖြည့်သွင်းသည်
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

### `LinkAddr` နှင့် `LinkMeta`

`LinkAddr` သည် unified layout ဖြင့် link address အမျိုးမျိုးကို ကိုယ်စားပြုသည်။ `kind`၊ `port_hint`၊ ဘိုက် ၁၆ `ip` (IPv4 ကို `::ffff:a.b.c.d` အဖြစ် သိမ်းဆည်း) နှင့် `scope_id` တို့ဖြင့် `ADDR_WIRE_LEN` ဘိုက် အရှည်သတ်မှတ်ထားသော fixed-length encoding ဖြင့် ရေးသားသည်။

`unspec(kind)` သည် placeholder address ကို ဖန်တီးသည်။ `loopback_v4(port)` သည် စမ်းသပ်မှုနှင့် loopback benchmark အတွက် `127.0.0.1` IPv4 loopback link address ကို တည်ဆောက်သည်။ `from_socket_addr` / `from_tcp_addr` တို့က `SocketAddr` မှ တည်ဆောက်ပေးသည်။ `to_socket_addr` သည် UDP/TCP address များအတွက်သာ ရလဒ်ပြန်ပေးသည်။ `is_v4_mapped` သည် IPv4 mapped prefix ဖြစ်မဖြစ် စစ်ဆေးသည်။

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` တို့က address သည် globally routable ဖြစ်မဖြစ် စစ်ဆေးပြီး private network segments၊ CGNAT၊ Fake-IP၊ loopback၊ link-local နှင့် documentation address များကို ဖယ်ရှားသည်။ `mpath-pubip` နှင့် `mpath-doh` တို့သည် ဤစစ်ဆေးမှုစနစ်ကို ပြန်လည်အသုံးပြုသည်။

`LinkMeta` သည် bind လုပ်ပြီးနောက် ပြောင်းလဲမသော metadata ဖြစ်သည်။ Link နံပါတ် `id`၊ အမျိုးအစား `kind`၊ capabilities `caps`၊ packet တစ်ခုလျှင် အမြင့်ဆုံး `mtu`၊ GSO max segment count `gso_max_seg` နှင့် local address `local` တို့ပါဝင်သည်။

### ရွေးချယ်နိုင်သော IP encode/decode

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` တို့သည် ဘိုက် ၁ family marker (`0` / `4` / `6`) နှင့် ဘိုက် ၄/၁၆ address ကို အသုံးပြု၍ ရွေးချယ်နိုင်သော IPv4/IPv6 endpoint များကို encode လုပ်သည်။ `bbb` နှင့် `msync` တို့၏ control-plane message များတွင် ပြန်လည်အသုံးပြုနိုင်သည်။

### `LinkKind` နှင့် `LinkCaps`

`LinkKind` သည် `UdpV4` / `UdpV6` / `UdpDual`၊ `TcpV4` / `TcpV6` / `TcpDual`၊ `Relay`၊ `Overlay`၊ `InMemory` နှင့် `Custom` တို့ကို အကျုံးဝင်သည်။ `is_udp` / `is_tcp` / `is_socket` တို့ကို branch လုပ်ရာတွင် အသုံးပြုသည်။

`LinkCaps` သည် `u16` capability bit များဖြစ်သည်။

- `BATCH_SEND` / `BATCH_RECV`：batch ပို့/ရယူ။
- `GSO` / `GRO`：send-side segment offloading နှင့် receive-side aggregation။
- `ECN`：ECN mark ကို ဖတ်/ရေးနိုင်သည်။
- `IPV6`：IPv6 link။
- `LOCAL_ONLY`：local machine တွင်သာ အသုံးပြုနိုင်သည်။
- `RELIABLE_STREAM`：reliable in-order stream carrier ဖြစ်သဖြင့် packet-level retransmission နှင့် congestion control ကို လွှားသွားသည်။
- `MULTIPLEX_RELAY`：ကြားခံပို့ဆောင်မှု ပေါင်းစပ် frame ပုံစံ။
- `MAY_FRAGMENT`：fragment မဖြစ်စေကြောင်း အာမမခံနိုင်သဖြင့် upper-layer MTU discovery ကို လွှားသွားသည်။

### `RxMeta`

Receive completion metadata များ：`len` သည် valid byte count၊ `src` သည် peer address၊ `gso_seg` သည် aggregated segment count၊ `ecn` သည် ECN bit၊ `head` သည် plaintext start offset နှင့် `buf_idx` သည် slot index ဖြစ်သည်။ `plain` သည် offload info မပါသော default value ကို တည်ဆောက်ပေးသည်။

### `AsyncLink` နှင့် `OwnedBuf`

`OwnedBuf` သည် pooled buffer ၏ ownership abstraction ဖြစ်သည်။ `as_slice` / `as_mut_slice`၊ `clear`၊ `copy_from`၊ `try_copy_from` (capacity မလုံလောက်ပါက `false` ပြန်ပေးသည်)၊ `truncate`၊ `capacity` နှင့် optional `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` တို့ပါဝင်သည်။ `Vec<u8>` သည် ဤ trait ကို အကောင်အထည်ဖော်ထားပြီးဖြစ်သည်။

`AsyncLink<B: OwnedBuf>` သည် runtime နှင့် မချိတ်ဆက်ထားသဖြင့် ပြန်ပေးသော future တွင် `Send` constraint မပါပေ။

- `meta`：`&LinkMeta` ကို ပြန်ပေးသည်။
- `send_to(dst, buf)` / `recv_from(buf)`：ပို့/ရယူပြီးနောက် buffer ကို ပြန်အပ်ကာ `(result, buf)` ကို ပြန်ပေးသည်။
- `recv_meta_from(buf)`：`RxMeta` နှင့်အတူ ရယူသည်။ `recv_meta_bytes` သည် `BytesMut` ထဲသို့ တိုက်ရိုက်ရယူပြီး မထောက်ပံ့သော backend များတွင် `Unsupported` ကို ပြန်ပေးသည်။
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`：non-blocking fast path ဖြစ်ပြီး `None` သည် `WouldBlock` သို့မဟုတ် မထောက်ပံ့ကြောင်း ဖော်ပြသည်။
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`：headroom ကို reserve လုပ်ခြင်း၊ in-place ဖြင့် encapsulate ခြင်းနှင့် ပြင်ဆင်ပြီးသား buffer ကို ပို့ဆောင်ခြင်း။
