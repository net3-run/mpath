# لینکی پاکێتی بەبێ داتای ڕان‌تایم

مۆدێلێکی لینک بۆ لایەی گواستنەوە کە لە جێبەجێکردنی سوکێت جیاکراوەتەوە: `LinkAddr` / `LinkMeta` ناونیشان، MTU و تواناکان وەسف دەکەن، `AsyncLink` / `OwnedBuf`یش گواستنەوە و وەرگرتنی ناهەماهەنگ بە شێوازی گەڕاندنەوەی خاوەندارێتی وەسف دەکەن.

بزوێنەری چەندڕێڕەوتی بەپێی `LinkAddr` لینک هەڵدەبژێرێت، بەپێی `LinkCaps` بڕیار لەسەر پڕۆسەکردنی کۆمەڵەیی، GSO، ECN و دۆزینەوەی MTU دەدات، پێویست نییە بزانێت چینە ژێرەوەکە UDP، TCP، ڕێلە یان ڕینگبەندی ناو بیرگەیە.

فۆرماتی هێڵ لەلایەن [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) جێبەجێ کراوە؛ درایڤەری ناهەماهەنگ دەتوانرێت بە [hio](https://atomgit.com/net3/hio) پەیوەست بکرێت.

## بەکارهێنان و ڕووکار

```rust
//! پیشاندانی دروستکردن و کۆدکردن/کۆدشکاندنی دووئاراستەی `LinkAddr` و `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // دوای کۆدکردن، لە هەمان بافەرەوە کۆد دەشکێندرێتەوە، ناونیشانەکە دەبێت بە تەواوی بگەڕێتەوە
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // کاتی بەستنی لینک، زانیارییە ستاتیکییەکانی مێتا یەکجار تێدەنرێن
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

### `LinkAddr` و `LinkMeta`

`LinkAddr` بە ڕێکخستنێکی یەکگرتوو جۆرە جیاوازەکانی ناونیشانی لینک پیشان دەدات: `kind`، `port_hint`، `ip`ی 16 بایتی (IPv4 وەک `::ffff:a.b.c.d` هەڵدەگیرێت) و `scope_id`؛ بە درێژیی جێگیر بە `ADDR_WIRE_LEN` بایت کۆد دەکرێت.

`unspec(kind)` ناونیشانێکی جێگرەوە دروست دەکات؛ `loopback_v4(port)` ناونیشانی لینکی ڕینگبەندی IPv4ی `127.0.0.1` دروست دەکات، بۆ تاقیکردنەوە و بنچمارکی ڕینگبەندی بەکاردێت؛ `from_socket_addr` / `from_tcp_addr` لە `SocketAddr` دروست دەکرێن؛ `to_socket_addr` تەنها بۆ ناونیشانەکانی UDP/TCP ئەنجام دەگەڕێنێتەوە؛ `is_v4_mapped` دیاری دەکات پێشگرەی نەخشاندنی IPv4 هەیە یان نا.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` دیاری دەکەن ناونیشانەکە گشتی و ڕێڕەوت‌پذیرە یان نا؛ تۆڕە تایبەتەکان، CGNAT، Fake-IP، ڕینگبەندی، لینک-لۆکاڵ و ناونیشانە بەڵگەنامەییەکان دەبەخشن؛ `mpath-pubip` و `mpath-doh` هەمان سیستەمی هەڵسەنگاندن دووبارە بەکاردەهێنن.

`LinkMeta` وەسفێکە کە دوای بەستن چیتر ناگۆڕێت: ژمارەی لینک `id`، جۆر `kind`، تواناکان `caps`، زۆرترین قەبارەی پاکێت `mtu`، زۆرترین ژمارەی پارچەی GSO `gso_max_seg` و ناونیشانی ناوخۆ `local`.

### کۆدکردن و کۆدشکاندنی هەڵبژاردەیی IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` بە نیشانەیەکی 1 بایتی بۆ بنەما (`0` / `4` / `6`) + 4/16 بایت ناونیشان، کۆتاییەکانی IPv4/IPv6 بە شێوەی هەڵبژاردەیی کۆد دەکەن؛ بۆ دووبارە بەکارهێنانی پەیامەکانی ڕووکاری کۆنترۆڵی `bbb` و `msync` بەکاردێن.

### `LinkKind` و `LinkCaps`

`LinkKind` ئەمانە دەگرێتەوە: `UdpV4` / `UdpV6` / `UdpDual`، `TcpV4` / `TcpV6` / `TcpDual`، `Relay`، `Overlay`، `InMemory` و `Custom`؛ `is_udp` / `is_tcp` / `is_socket` بۆ لق‌بەندی بەکاردێن.

`LinkCaps` بیتەکانی توانای `u16`ن:

- `BATCH_SEND` / `BATCH_RECV`: گواستنەوە و وەرگرتنی کۆمەڵەیی.
- `GSO` / `GRO`: باربەستکردنی پارچەکردن لە ناردن و یەکخستن لە وەرگرتن.
- `ECN`: خوێندنەوە و نووسینی نیشانەکانی ECN.
- `IPV6`: لینکی IPv6.
- `LOCAL_ONLY`: تەنها لەسەر هەمان ئامێر بەردەستە.
- `RELIABLE_STREAM`: هەڵگری ڕەوتی متمانەپێکراو و ڕیزبەندی‌کراو؛ دووبارەناردنەوەی ئاستی پاکێت و کۆنترۆڵی قەرەباڵغی پشتگوێ دەخات.
- `MULTIPLEX_RELAY`: فۆرماتی فریمی ڕێلەی چەندکەلوپەل.
- `MAY_FRAGMENT`: ناتوانرێت دڵنیایی بدرێت کە پارچەکردن ڕوو نادات؛ دۆزینەوەی MTU بۆ ئاستە سەرەوەکان پشتگوێ دەخات.

### `RxMeta`

زانیاریی مێتای تەواوبوونی وەرگرتن: `len` ژمارەی بایتە بەکارهاتووەکان، `src` ناونیشانی لایەنی بەرامبەر، `gso_seg` ژمارەی پارچە یەکخراوەکان، `ecn` بیتەکانی ECN، `head` ئۆفستەتی دەستپێکی دەقە ڕوونەکە و `buf_idx` نیشاندەری شوێنی بافەر. `plain` بەهای بنەڕەتی بێ زانیاریی باربەستکردن دروست دەکات.

### `AsyncLink` و `OwnedBuf`

`OwnedBuf` ئەبستراکشنێکی خاوەندارێتی بۆ بافەری کۆمەڵەییە: `as_slice` / `as_mut_slice`، `clear`، `copy_from`، `try_copy_from` (کاتی کەمبوونی گنجایش `false` دەگەڕێنێتەوە)، `truncate`، `capacity`، هەروەها بە هەڵبژاردە `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ئەم تایبەتمەندییەی جێبەجێ کردووە.

`AsyncLink<B: OwnedBuf>` بە ڕان‌تایمەوە بەستراو نییە و futureی گەڕاوەکە هیچ سنووردارییەکی `Send`ی لەگەڵدا نییە:

- `meta`: `&LinkMeta` دەگەڕێنێتەوە.
- `send_to(dst, buf)` / `recv_from(buf)`: دوای گواستنەوە یان وەرگرتن بافەرەکە دەگەڕێنێتەوە و `(ئەنجام، buf)` دەگەڕێنێتەوە.
- `recv_meta_from(buf)`: لەگەڵ `RxMeta` وەریدەگرێت؛ `recv_meta_bytes` ڕاستەوخۆ بۆ `BytesMut` وەریدەگرێت و ئەگەر پشتەوەکە پشتگیری نەکات `Unsupported` دەگەڕێنێتەوە.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ڕێڕەوی خێرای ناپەستاندراو؛ `None` واتە `WouldBlock` یان پشتگیری ناکرێت.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: پێش‌ڕێزگرتنی سەرەوە، پێچانەوە لە شوێنی خۆی و ناردنی بافەری ئامادەکراو.
