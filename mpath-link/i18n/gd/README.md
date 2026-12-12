# Ceangal pacaidean-dàta gun dàta aig ìre ruith

Mìneachaidh an modail cheangail airson an ìre tar-gheallach, dealach o chur an gnìomh socket: `LinkAddr` / `LinkMeta` a' toirt sgrìobhadh seòladh, MTU is comasan, `AsyncLink` / `OwnedBuf` a' toirt sgrìobhadh iomlaid asistearach far a bheil còd a' tilleadh.

Taghaidh an innleag ioma-ghàrraidh ceangal a rèir `LinkAddr`, agus gheibh e co-dhùnadh mu phròiseasachd baide, GSO, ECN is lorg MTU a rèir `LinkCaps`, gun a bhith agad a bhith a' tuigsinn an e UDP, TCP, reile no loopback cuimhne a th' ann san ìre gu h-ìosal.

Chaidh foirmle uèir a chur an gnìomh le [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); faodas draibeadaire asistearach a cheangal ri [hio](https://atomgit.com/net3/hio).

## Cleachdadh is Eadar-aghaidh

```rust
//! Sealltain togail, codachadh is dhì-chodachadh air an aon chuairt do `LinkAddr` is `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Às deidh codachaidh, dhì-chodach bhon aon bhiar; bu chòir don sheòladh a bhith air a thilleadh gu tur
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Nuair a dhùineas tu ceangal, lìon a-steach am meata-dhàta stèidhichte aon uair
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

### `LinkAddr` is `LinkMeta`

`LinkAddr` a' cleachdadh còmhdhàil aonaichte airson seòladaichean ceangail de gach seòrsa: `kind`, `port_hint`, `ip` 16 bhiad (IPv4 air a shàbhaladh mar `::ffff:a.b.c.d`) is `scope_id`, codachadh fada seasmhach mar `ADDR_WIRE_LEN` bhiad.

`unspec(kind)` a' gineadh seòladh àite; `loopback_v4(port)` a' togail seòladh ceangail cuairt-muinn IPv4 airson `127.0.0.1`, airson deuchainn is bun-stàite cuairt-muinn; `from_socket_addr` / `from_tcp_addr` a' togail bho `SocketAddr`; `to_socket_addr` a' tilleadh toradh a-mhainn airson seòladaichean UDP/TCP; `is_v4_mapped` a' dearbhadh ro-rach IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` a' dearbhadh a bheil seòladh ri fhaighinn air feadh an t-saoghail, le seachdainean lìonra prìobhaideach, CGNAT, Fake-IP, cuairt-muinn, seòladh ceangail-àite is seòladaichean doca air an cur air falbh; `mpath-pubip` is `mpath-doh` a' cur an aon dhearbhadh an abhainn.

`LinkMeta` is mhìneachadh nach atharraich às deidh ceangal: àireamh cheangail `id`, seòrsa `kind`, comasan `caps`, cuingeal paca aon `mtu`, àireamh as motha de sgìobaichean GSO `gso_max_seg` is seòladh àite `local`.

### Codachadh is dhì-chodachadh IP roghnach

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` a' codachadh crìoch-phuing IPv4/IPv6 roghnach le comharra teaghlach 1 bhiad (`0` / `4` / `6`) + seòladh 4/16 bhiad, airson a chur an abhainn le teachdaichean smachd `bbb` is `msync`.

### `LinkKind` is `LinkCaps`

`LinkKind` a' còmhdach `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` is `Custom`; `is_udp` / `is_tcp` / `is_socket` airson ro-innse.

`LinkCaps` is bitichean comais `u16`:

- `BATCH_SEND` / `BATCH_RECV`: iomlaid ann an baide.
- `GSO` / `GRO`: toirt air falbh sgìobaichean cur is cruinneachadh faighinn.
- `ECN`: comas leughadh is sgrìobhadh comharran ECN.
- `IPV6`: ceangal IPv6.
- `LOCAL_ONLY`: air a' mheacanaig seo a-mhainn.
- `RELIABLE_STREAM`: iompraire sruth earbsach òrdaichte, a' leum thar ath-chur paca is smachd sàbhaig.
- `MULTIPLEX_RELAY`: foirmle frèam reile il-riog.
- `MAY_FRAGMENT`: chan urrainn dearbhadh nach eil sgìobadh ann, leum thar lorg MTU gu h-àrd.

### `RxMeta`

Meata-dhàta crìochnaichte faighinn: `len` àireamh bhiad dearbh, `src` seòladh an taobh eile, `gso_seg` àireamh sgìobaichean cruinnichte, `ecn` bitichean ECN, `head` togha tòisich taidh-cainnt is `buf_idx` innleasgeal sgoth. `plain` a' togail luach bunaiteach gun fiosrachadh toirt air falbh.

### `AsyncLink` is `OwnedBuf`

`OwnedBuf` is cruth còd air bhiar phuig: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (a' tilleadh `false` ma tha comas ganntach), `truncate`, `capacity`, is roghainnean `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` a' cur an gnìomh an fheart seo.

`AsyncLink<B: OwnedBuf>` nach eil a' ceangal ri runtime, chan eil cuingeal `Send` air an fhuture a thillear:

- `meta`: a' tilleadh `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: bhiar air a thilleadh às deidh cur is faighinn, `(toradh, buf)` air a thilleadh.
- `recv_meta_from(buf)`: le `RxMeta` ann; `recv_meta_bytes` a' faighinn gu dìreach a-steach do `BytesMut`, a' tilleadh `Unsupported` airson cùl-fhannan gun taic.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: slighe luath gun blosgadh, `None` a' ciallachadh `WouldBlock` no gun taic.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ceann air a chur an stàil, pacadh anns an àite, is cur bhiar deiseil.
