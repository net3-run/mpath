# የሩጫ ጊዜ የሌለው የዳታግራም ገመድ

ለማስተላለፊያ ንብርብር ከሶኬት አጠቃሴ ጋር የተነጣጠለ የገመድ ሞዴል ያብራራል፦ `LinkAddr` / `LinkMeta` አድራሻ፣ MTU እና ችሎታዎችን ይገልጻሉ፤ `AsyncLink` / `OwnedBuf` ደግሞ ባለቤትነትን በመመለስ የሚከናወን ምትኬ ማስተላለፍን ይገልጻሉ።

ባለብዙ መንገድ ኢንጂን በ`LinkAddr` መሠረት ገመዱን ይመርጣል፣ በ`LinkCaps` መሠረት ደግሞ የቡድን ሥራ፣ GSO፣ ECN እና MTU ምርመራን ይወስናል፤ መሠረታዊው UDP፣ TCP፣ ሬሌይ ወይም የሜሞሪ ዙር መሆኑን መረዳት አያስፈልገውም።

የመስመር ቅርጹ በ[mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ተግባራዊ ሆኗል፤ ምትኬ ድራይቩም ከ[hio](https://atomgit.com/net3/hio) ጋር ሊገናኝ ይችላል።

## አጠቃቀም እና መሳቢያዎች

```rust
//! `LinkAddr` እና `LinkMeta`ን ማገንባትና ወደ ሁለቱም አቅጣጫዎች መኮድ/መነቃት ማሳያ።

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // ከተኮደ በኋላ ከተመሳሳይ ቡፈር ውስጥ ሲነብ ፣ አድራሻው ሙሉ በሙሉ መመለስ አለበት
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // ገመዱን ሲያያዙ የቋሚ ሜታ መረጃውን በአንድ ጊዜ ይሙሉ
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

### `LinkAddr` እና `LinkMeta`

`LinkAddr` የተለያዩ የገመድ አድራሻዎችን በአንድ ዓይነት አወቃቀር ይወክላል፦ `kind`፣ `port_hint`፣ 16 ባይት `ip` (IPv4 ሲሆን `::ffff:a.b.c.d` ተደርጎ ይቀመጣል) እና `scope_id`፤ ቋሚ ርዝመት ያለው ኮድ `ADDR_WIRE_LEN` ባይቶች ነው።

`unspec(kind)` የቦታ ምልክት አድራሻ ይፈጥራል፤ `loopback_v4(port)` ለሙከራ እና ለዙር መደበኛ ለውጥ የሚውል `127.0.0.1` IPv4 ዙር የገመድ አድራሻ ይገነባል፤ `from_socket_addr` / `from_tcp_addr` ከ`SocketAddr` ይገነባሉ፤ `to_socket_addr` ለUDP/TCP አድራሻዎች ብቻ ውጤት ይመልሳል፤ `is_v4_mapped` ደግሞ IPv4 ማሰሪያ ቅድመ ቅጥያ መኖሩን ይለያል።

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` አድራሻው ዓለም አቀፍ ሊመራ የሚችል መሆኑን ይለያሉ፤ የግል ኔትወርክ ክፍሎችን፣ CGNATን፣ Fake-IPን፣ ዙርን፣ የገመድ ቦታ እና የሰነድ አድራሻዎችን ይገድባሉ፤ `mpath-pubip` እና `mpath-doh` ይህንን የምርመራ ስብስብ ደጋግመው ይጠቀማሉ።

`LinkMeta` ከተያያዘ በኋላ የማይለወጥ መግለጫ ነው፦ የገመድ ቁጥር `id`፣ ዓይነት `kind`፣ ችሎታ `caps`፣ በአንድ ፓኬት ላይ የሚደርሰው ከፍተኛ ወሰን `mtu`፣ የGSO ከፍተኛ የክፍል ብዛት `gso_max_seg` እና የአካባቢ አድራሻ `local`።

### ምርጫዊ IP ኮድ/ነቃት

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 ባይት የቡድን ምልክት (`0` / `4` / `6`) + 4/16 ባይት የአድራሻ ኮድ በመጠቀም ምርጫዊ IPv4/IPv6 መጨረሻዎችን ይኮዳል/ይነቃል፤ ይህም ለ`bbb` እና `msync` የቁጥጥር ገጽታ መልእክቶች ዳግም ለመጠቀም ነው።

### `LinkKind` እና `LinkCaps`

`LinkKind` የ`UdpV4` / `UdpV6` / `UdpDual`፣ `TcpV4` / `TcpV6` / `TcpDual`፣ `Relay`፣ `Overlay`፣ `InMemory` እና `Custom`ን ይሸፍናል፤ `is_udp` / `is_tcp` / `is_socket` ለቅርንጫፍ ምርጫ ይጠቀማሉ።

`LinkCaps` የ`u16` ችሎታ ቢቶች ናቸው፦

- `BATCH_SEND` / `BATCH_RECV`፦ በቡድን ማስተላለፍና ማግኘት።
- `GSO` / `GRO`፦ የማስተላለፍ ክፍል ማራከብና የማግኘት ማጠራቀም።
- `ECN`፦ ECN ምልክቶችን ማንበብና ማጻፍ።
- `IPV6`፦ IPv6 ገመድ።
- `LOCAL_ONLY`፦ በአካባቢው ብቻ ሊጠቀምባቸው ይችላል።
- `RELIABLE_STREAM`፦ ተመራማሪና ቅደም ተከተል ያለው የፍሰት መሸከሚያ፤ የፓኬት ደረጃ ዳግም ማስተላለፍን እና የጫና መቆጣጠርን ይዘልቃል።
- `MULTIPLEX_RELAY`፦ የሬሌይ ዳግም ማጠቃለያ ፍሬም ቅርጽ።
- `MAY_FRAGMENT`፦ ሳይከፋፈል መቆየትን ማረጋገጥ አይቻልም፤ ወደ ላይ የMTU ምርመራን ይዘልቃል።

### `RxMeta`

የተጠናቀቀ የማግኘት ሜታ መረጃ፦ `len` ተግባራዊ ባይቶች፣ `src` የተቃራኒው አድራሻ፣ `gso_seg` የተጠራቀሙ ክፍሎች ብዛት፣ `ecn` የECN ቢቶች፣ `head` የግልጽ ጽሑፍ መነሻ ማዛወሪያ እና `buf_idx` የቦታ መለኪያ። `plain` ያለማራከብ መረጃ ያለውን መደበኛ እሴት ይገነባል።

### `AsyncLink` እና `OwnedBuf`

`OwnedBuf` የቡድን ቡፈር ባለቤትነት አብስትራክሽን ነው፦ `as_slice` / `as_mut_slice`፣ `clear`፣ `copy_from`፣ `try_copy_from` (ቦታው በቂ ካልሆነ `false` ይመልሳል)፣ `truncate`፣ `capacity`፣ እንዲሁም ምርጫዊ `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`። `Vec<u8>` ይህንን ባህሪ አስፈጽሟል።

`AsyncLink<B: OwnedBuf>` ከሩጫ ጊዜ አይተያያዝም፤ የሚመልሰው future `Send` ገደብ የለውም፦

- `meta`፦ `&LinkMeta` ይመልሳል።
- `send_to(dst, buf)` / `recv_from(buf)`፦ ከተላለፈ/ከተገኘ በኋላ ቡፈሩን ይመልሳል፤ `(ውጤት, buf)` ይመልሳል።
- `recv_meta_from(buf)`፦ `RxMeta`ን አካታችቶ ይመልሳል፤ `recv_meta_bytes` በቀጥታ ወደ `BytesMut` ይቀበላል፤ የማይደገፉ ጀርባዎች `Unsupported` ይመልሳሉ።
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`፦ ያለመጠበቅ ፈጣን መንገዶች፤ `None` `WouldBlock` ወይም ያልተደገፈ መሆኑን ያመለክታል።
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`፦ የፊት ቦታን ለመታደስ፣ በቦታው ላይ ለመሸፈን እና ቀድሞ የተዘጋጀውን ቡፈር ለመላክ ናቸው።
