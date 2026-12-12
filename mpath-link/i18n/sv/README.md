# Datauppslagslänkar utan körtidsberoende

Definierar en länkmodell för transportlagret som är frikopplad från socket-implementeringen: `LinkAddr` / `LinkMeta` beskriver adress, MTU och förmågor, medan `AsyncLink` / `OwnedBuf` beskriver asynkron sändning och mottagning där äganderätten återlämnas.

Multipath-motorn väljer länkar baserat på `LinkAddr` och bestämmer batchbearbetning, GSO, ECN och MTU-sondering utifrån `LinkCaps`. Den behöver inte känna till om underliggande transport är UDP, TCP, relä eller minnescirkel.

Linjeformatet implementeras av [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); den asynkrona drivrutinen kan anslutas till [hio](https://atomgit.com/net3/hio).

## Användning och gränssnitt

```rust
//! Demonstrerar konstruktion samt kodning och avkodning fram och tillbaka av `LinkAddr` och `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Efter kodning ska adressen återställas exakt vid avkodning från samma buffert.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Vid bindning av en länk fylls statisk metadata i ett enda anrop.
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

### `LinkAddr` och `LinkMeta`

`LinkAddr` använder en enhetlig layout för att representera olika länkadresser: `kind`, `port_hint`, 16 bytes `ip` (IPv4 lagras som `::ffff:a.b.c.d`) och `scope_id`. Den fasta kodningen är `ADDR_WIRE_LEN` bytes.

`unspec(kind)` genererar en platshållaradress; `loopback_v4(port)` skapar en IPv4-loopback-adress för `127.0.0.1`, avsedd för testning och loopback-benchmarking; `from_socket_addr` / `from_tcp_addr` skapar adresser från `SocketAddr`; `to_socket_addr` returnerar endast ett resultat för UDP/TCP-adresser; `is_v4_mapped` avgör om en IPv4-mappningsprefix finns.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` avgör om en adress är globalt routbar, genom att exkludera privata nätverkssegment, CGNAT, Fake-IP, loopback, länklokala och dokumentationsadresser; `mpath-pubip` och `mpath-doh` återanvänder denna logik.

`LinkMeta` är en oföränderlig beskrivning efter bindning: länk-ID `id`, typ `kind`, förmågor `caps`, maximal paketstorlek `mtu`, maximalt antal GSO-segment `gso_max_seg` och lokal adress `local`.

### Valfri IP-kodning och -avkodning

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` använder en 1-bytes familjemarkör (`0` / `4` / `6`) följt av 4/16 bytes för att koda valfria IPv4/IPv6-slutpunkter. Detta återanvänds av `bbb` och `msync` för kontrollplansmeddelanden.

### `LinkKind` och `LinkCaps`

`LinkKind` täcker `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` och `Custom`; `is_udp` / `is_tcp` / `is_socket` används för förgrening.

`LinkCaps` är en `u16` med förmågebitar:

- `BATCH_SEND` / `BATCH_RECV`: batchvis sändning och mottagning.
- `GSO` / `GRO`: avlastning för segmentering vid sändning och aggregering vid mottagning.
- `ECN`: ECN-flaggor kan läsas och skrivas.
- `IPV6`: IPv6-länk.
- `LOCAL_ONLY`: endast tillgänglig lokalt.
- `RELIABLE_STREAM`: tillförlitlig och ordnad strömtransport, vilket skippar paketnivå-omskickning och flödeskontroll.
- `MULTIPLEX_RELAY`: reläformat med multipleksering.
- `MAY_FRAGMENT`: fragmentering kan inte garanteras undvikas, så MTU-sondering uppåt skippas.

### `RxMeta`

Metadata vid mottagningsklarhet: `len` för giltiga bytes, `src` för avsändaradress, `gso_seg` för antal aggregerade segment, `ecn` för ECN-bitar, `head` för offset till början av klartexten och `buf_idx` för slot-index. `plain` skapar ett standardvärde utan avlastningsinformation.

### `AsyncLink` och `OwnedBuf`

`OwnedBuf` är en ägarabstraktion för buffertar från en buffertpool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (returnerar `false` om kapaciteten är otillräcklig), `truncate`, `capacity` samt valfria `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementerar redan detta gränssnitt.

`AsyncLink<B: OwnedBuf>` är inte bunden till körtid och returnerar futures utan `Send`-begränsning:

- `meta`: returnerar `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: sänder och tar emot, varpå bufferten återlämnas; returnerar `(resultat, buf)`.
- `recv_meta_from(buf)`: tar emot med `RxMeta`; `recv_meta_bytes` tar emot direkt till en `BytesMut`, och backend som inte stöder detta returnerar `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: snabba icke-blockerande vägar; `None` indikerar `WouldBlock` eller att operationen inte stöds.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserverar utrymme i början, inkapslar på plats och skickar en redan förberedd buffert.
