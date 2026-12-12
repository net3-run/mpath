# Dim cyswllt data rhaglen-ryngweithiol

Diffinnir model cyswllt a ddatgysylltodd y gweithrediad soced ar gyfer y haen drosglwyddo: disgrifia `LinkAddr` / `LinkMeta` yr cyfeiriad, yr MTU a'r galluoedd, tra disgrifia `AsyncLink` / `OwnedBuf` y rhyngweithio asincronaidd lle caiff perchnogaeth ei dychwelyd wrth anfon a derbyn.

Mae'r peiriant aml-lwybr yn dewis cyswllt yn ôl `LinkAddr`, ac yn penderfynu ar brosesu grŵp, GSO, ECN a phrofi MTU yn ôl `LinkCaps`, heb angen gwybod a yw'r haen isaf yn UDP, TCP, rhedegwr neu gylchdroi cof.

Gwireddir y fformat llinell gan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); gall y gyriant asincronaidd gysylltu â [hio](https://atomgit.com/net3/hio).

## Defnydd a rhyngwyneb

```rust
//! Dangosfa o adeiladu a chodio/dadcodio `LinkAddr` a `LinkMeta` yn y ddwy gyfeiriad.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Ar ôl codio, dylai dadcodio o'r un byffer adfer y cyfeiriad yn gyfan gwbl
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Wrth gysylltu cyswllt, llenwch y metainfomiad statig unwaith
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

### `LinkAddr` a `LinkMeta`

Mae `LinkAddr` yn defnyddio cynllun unedig i gynrychioli gwahanol fathau o gyfeiriadau cyswllt: `kind`, `port_hint`, 16 bait o `ip` (mabwysiedir IPv4 fel `::ffff:a.b.c.d`) a `scope_id`; mae'r codiad hyd-safonol yn cymryd `ADDR_WIRE_LEN` bait.

Mae `unspec(kind)` yn cynhyrchu cyfeiriad lleoliad; mae `loopback_v4(port)` yn adeiladu cyfeiriad cyswllt cylchdroi IPv4 `127.0.0.1` ar gyfer profion a meincnodau cylchdroi; mae `from_socket_addr` / `from_tcp_addr` yn adeiladu o `SocketAddr`; dim ond ar gyfer cyfeiriadau UDP/TCP y mae `to_socket_addr` yn dychwelyd canlyniad; mae `is_v4_mapped` yn penderfynu a oes rhagflaenydd mabwysiad IPv4.

Mae `is_public_ipv4` / `is_public_ipv6` / `is_public_ip` yn penderfynu a yw'r cyfeiriad yn rhyngweithiol yn fyd-eang, gan eithrio rhwydweithiau preifat, CGNAT, Fake-IP, cylchdroi, cyswllt-leol a chyfeiriadau dogfennu; mae `mpath-pubip` a `mpath-doh` yn ail-ddefnyddio'r set hon o benderfyniadau.

Mae `LinkMeta` yn ddisgrifiad nad yw'n newid ar ôl ei gysylltu: rhif y cyswllt `id`, math `kind`, galluoedd `caps`, terfyn uchaf pecyn unigol `mtu`, nifer uchaf segmentau GSO `gso_max_seg` a'r cyfeiriad lleol `local`.

### Dadcodio/codio IP dewisol

Mae `encode_opt_ip(ip, w)` / `decode_opt_ip(r)` yn defnyddio nod marc teulu 1 bait (`0` / `4` / `6`) + 4/16 bait o gyfeiriad i godio pwyntiau terfyn IPv4/IPv6 yn ddewisol, er mwyn i `bbb` a `msync` ail-ddefnyddio negeseuon plât rheoli.

### `LinkKind` a `LinkCaps`

Mae `LinkKind` yn cwmpasu `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` a `Custom`; defnyddir `is_udp` / `is_tcp` / `is_socket` ar gyfer branio.

Mae `LinkCaps` yn ffit o alluoedd `u16`:

- `BATCH_SEND` / `BATCH_RECV`: prosesu grŵp ar gyfer anfon a derbyn.
- `GSO` / `GRO`: dadlwytho segmentu ar gyfer anfon a chasglu ar gyfer derbyn.
- `ECN`: gallu i ddarllen a ysgrifennu marciau ECN.
- `IPV6`: cyswllt IPv6.
- `LOCAL_ONLY`: ar gael yn lleol yn unig.
- `RELIABLE_STREAM`: cludydd llif dibynadwy a threfnus, gan neilltuo ail-geisio ar lefel pecyn a rheoli prinder.
- `MULTIPLEX_RELAY`: fformat ffrâm aml-ddefnyddiol ar gyfer rhedegwr.
- `MAY_FRAGMENT`: ni ellir gwarantu na fydd y pecynnau'n cael eu rhannu, felly neilltuo profi MTU i fyny.

### `RxMeta`

Metainfomiad ar ôl derbyn: `len` yw nifer y byddau dilys, `src` yw cyfeiriad y pâr, `gso_seg` yw nifer segmentau casglu GSO, `ecn` yw bitiau ECN, `head` yw'r ystum dechrau testun clir, a `buf_idx` yw mynegai'r slot. Mae `plain` yn adeiladu gwerth rhagosol heb wybodaeth dadlwytho.

### `AsyncLink` a `OwnedBuf`

Mae `OwnedBuf` yn abstracsiwn perchnogaeth ar gyfer byfferi wedi'u grwpio: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (dychwelyd `false` os nad oes digon o le), `truncate`, `capacity`, a hefyd `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` yn ddewisol. Mae `Vec<u8>` eisoes wedi gwireddu'r nodwedd hon.

Nid yw `AsyncLink<B: OwnedBuf>` yn ymgorffori amser-ryngweithiol, ac nid yw'r future a ddychwelir yn cynnwys cyfyngiad `Send`:

- `meta`: dychwelyd `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: ar ôl anfon neu dderbyn, dychwelyd y byffer; dychwelyd `(canlyniad, buf)`.
- `recv_meta_from(buf)`: derbyn gyda `RxMeta`; mae `recv_meta_bytes` yn derbyn yn uniongyrchol i `BytesMut`, ac mae gweinyddion cefn nad ydynt yn ei gefnogi yn dychwelyd `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: llwybrau cyflym heb aros, lle mae `None` yn golygu `WouldBlock` neu nad yw'n cael ei gefnogi.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: ymddeithio pen, pecynnu yn y lle a anfon byfferi sydd eisoes wedi'u paratoi.
