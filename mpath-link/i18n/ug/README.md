# يۈرۈش ۋاقتى مۇناسىۋىتىسىز داگرامما زەنجىرى

يۆتكەش قاتلىمى ئۈچۈن سوكت ئىجرا قىلىشىدىن ئايرىلغان زەنجىر مودېلىنى بەلگىلەيدۇ: `LinkAddr` / `LinkMeta` ئادرېس، MTU ۋە ئىقتىدارلارنى تەسۋىرلەيدۇ؛ `AsyncLink` / `OwnedBuf` بولسا ئىگىدارلىقنى قايتۇرۇش ئۇسۇلىدىكى ئاسىنك خەۋەر يوللاش-قوبۇل قىلىشنى تەسۋىرلەيدۇ.

كۆپ يوللۇق مۇھەررىك `LinkAddr` بويىچە زەنجىر تاللايدۇ، `LinkCaps` بويىچە توپلاملاش، GSO، ECN ۋە MTU سىنىقىنى بەلگىلەيدۇ؛ ئاستى قاتلامنىڭ UDP، TCP، ۋاسىتىچى ياكى ئىچكى ساقلىغۇچ قايتىش زەنجىرى ئىكەنلىكىنى بىلىشى ھاجەتسىز.

سىم شەكلى [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ئارقىلىق ئىجرا قىلىنىدۇ؛ ئاسىنك ھەرىكەتلەندۈرگۈچنى [hio](https://atomgit.com/net3/hio) بىلەن ئۇلاشقا بولىدۇ.

## ئىشلىتىش ۋە ئارايۈز

```rust
//! `LinkAddr` ۋە `LinkMeta` نى قۇرۇپ، كودلاش-يېشىشنى كۆرسىتىدۇ.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // كودلانغاندىن كېيىن ئوخشاش بوفېردىن يېشىلگەندە، ئادرېس پۈتۈنلەي ئەسلىگە كېلىشى كېرەك
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // زەنجىرگە باغلىغاندا تۇراقلىق ماتېرىكىنى بىر قېتىملا تولدۇرىدۇ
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

### `LinkAddr` ۋە `LinkMeta`

`LinkAddr` بىرلىككە كەلگەن ئورۇنلاشتۇرۇش ئارقىلىق ھەر خىل زەنجىر ئادرېسلىرىنى ئىپادىلەيدۇ: `kind`، `port_hint`، 16 بايتلىق `ip` (IPv4 `::ffff:a.b.c.d` شەكلىدە ساقلىنىدۇ) ۋە `scope_id`؛ مۇقىم ئۇزۇنلۇقتا `ADDR_WIRE_LEN` بايت قىلىپ كودلىنىدۇ.

`unspec(kind)` ئورۇن تۇتۇش ئادرېسى ھاسىل قىلىدۇ؛ `loopback_v4(port)` سىناق ۋە قايتىش ئۆلچىمى ئۈچۈن `127.0.0.1` دىن ئىبارەت IPv4 قايتىش زەنجىرى ئادرېسى قۇرىدۇ؛ `from_socket_addr` / `from_tcp_addr` `SocketAddr` دىن ھاسىل قىلىدۇ؛ `to_socket_addr` پەقەت UDP/TCP ئادرېسلىرىدا نەتىجە قايتۇرىدۇ؛ `is_v4_mapped` IPv4 ماسلاشتۇرۇش ئالدىقى بار-يوقلۇقىنى تەكشۈرىدۇ.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ئادرېسنىڭ دۇنياۋى يوللىنىشچان ياكى ئەمەسلىكىنى تەكشۈرۈپ، خۇسۇسىي تور بۆلەكلىرى، CGNAT، Fake-IP، قايتىش زەنجىرى، زەنجىر ئىچى ۋە ھۆججەت ئادرېسلىرىنى چىقىرىۋېتىدۇ؛ `mpath-pubip` ۋە `mpath-doh` بۇ تەكشۈرۈش سىستېمىسىنى قايتا ئىشلىتىدۇ.

`LinkMeta` باغلانغاندىن كېيىن ئۆزگەرمەيدىغان تەسۋىر: زەنجىر نومۇرى `id`، تىپى `kind`، ئىقتىدارى `caps`، بىر باغلامنىڭ ئەڭ يۇقىرى چېكى `mtu`، GSO نىڭ ئەڭ كۆپ بۆلەك سانى `gso_max_seg` ۋە يەرلىك ئادرېس `local`.

### تاللاشلىق IP كودلاش-يېشىش

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 بايتلىق ئائىلە بەلگىسى (`0` / `4` / `6`) + 4/16 بايتلىق ئادرېس كودى ئارقىلىق تاللاشلىق IPv4/IPv6 ئۇچلارنى كودلايدۇ؛ بۇ `bbb` ۋە `msync` نىڭ كونترول يۈزى خەۋەرلىرىدە قايتا ئىشلىتىلىدۇ.

### `LinkKind` ۋە `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`، `TcpV4` / `TcpV6` / `TcpDual`، `Relay`، `Overlay`، `InMemory` ۋە `Custom` نى قاپلايدۇ؛ `is_udp` / `is_tcp` / `is_socket` شاخلىنىشقا ئىشلىتىلىدۇ.

`LinkCaps` بولسا `u16` ئىقتىدار بىتلىرى:

- `BATCH_SEND` / `BATCH_RECV`: توپلاملاش ئارقىلىق يوللاش-قوبۇل قىلىش.
- `GSO` / `GRO`: يوللاش بۆلەكلەش يۈكسىلتىشى ۋە قوبۇل قىلىش بىرلەشتۈرۈشى.
- `ECN`: ECN بەلگىسىنى ئوقۇش-يېزىشقا بولىدۇ.
- `IPV6`: IPv6 زەنجىرى.
- `LOCAL_ONLY`: پەقەت يەرلىك ماشىنىدا ئىشلىتىشكە بولىدۇ.
- `RELIABLE_STREAM`: ئىشەنچلىك تەرتىپلىك ئېقىم توشۇغۇچىسى؛ باغلام دەرىجىلىك قايتا يوللاش ۋە قىستىلىش كونتروللىنىشىنى تاشلايدۇ.
- `MULTIPLEX_RELAY`: ۋاسىتىچىنىڭ قايتا ئىشلىتىلىدىغان رامكا شەكلى.
- `MAY_FRAGMENT`: پارچىلانماسلىققا كاپالەتلىك قىلىشقا بولمايدۇ؛ يۇقىرىغا قاراپ MTU سىنىقىنى تاشلايدۇ.

### `RxMeta`

قوبۇل قىلىش تاماملانغاندىكى ماتېرىكا: `len` ئىشلىتىلگەن بايت سانى، `src` قارشى تەرەپ ئادرېسى، `gso_seg` بىرلەشتۈرۈلگەن بۆلەك سانى، `ecn` ECN بىتى، `head` ئوچۇق تېكىستنىڭ باشلىنىش يۆتكىلىشى ۋە `buf_idx` ئورۇن نومۇرى. `plain` يۈكسىلتىش ئۇچۇرى يوق ئالدىنقى قىممەتنى قۇرىدۇ.

### `AsyncLink` ۋە `OwnedBuf`

`OwnedBuf` بوفېر توپىدىكى ئىگىدارلىق ئابستراكتسىيەسى: `as_slice` / `as_mut_slice`، `clear`، `copy_from`، `try_copy_from` (سىغىمى يەتمىسە `false` قايتۇرىدۇ)، `truncate`، `capacity`، شۇنداقلا تاللاشلىق `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` بۇ ئالاھىدىلىكنى ئىجرا قىلغان.

`AsyncLink<B: OwnedBuf>` يۈرۈش ۋاقتىغا باغلانمايدۇ، قايتۇرۇلغان future دا `Send` چەكلىمىسى بولمايدۇ:

- `meta`: `&LinkMeta` قايتۇرىدۇ.
- `send_to(dst, buf)` / `recv_from(buf)`: يوللاش-قوبۇل قىلغاندىن كېيىن بوفېرنى قايتۇرىدۇ، `(نەتىجە, buf)` قايتۇرىدۇ.
- `recv_meta_from(buf)`: `RxMeta` بىلەن بىللە قوبۇل قىلىدۇ؛ `recv_meta_bytes` بىۋاسىتە `BytesMut` غا قوبۇل قىلىدۇ، قوللىمايدىغان ئارقا قاتلام `Unsupported` قايتۇرىدۇ.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: توسالغۇسىز تېز يول؛ `None` `WouldBlock` ياكى قوللىمايدىغانلىقنى بىلدۈرىدۇ.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: باش قىسمىغا ئورۇن ئايرىش، شۇ ئورۇندا قاپلاش ۋە ئالدىن تەييارلانغان بوفېرنى يوللاش.
