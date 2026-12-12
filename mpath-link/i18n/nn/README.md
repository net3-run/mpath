# Køyretidsfritt datagramsamband

Definerer ein koblingsmodell for transportlaget som er frikopla frå sokkelimplementeringa: `LinkAddr` / `LinkMeta` skildrar adresse, MTU og kapasitetar, medan `AsyncLink` / `OwnedBuf` skildrar asynkron sending og mottaking der eigarskapen blir levert tilbake.

Mangevegsmotoren vel koblingar ut frå `LinkAddr` og avgjer batchhandsaming, GSO, ECN og MTU-sondering ut frå `LinkCaps`. Han treng ikkje vite om underlaget er UDP, TCP, eit relé eller ei minneslykkje.

Linjeformatet er implementert av [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); den asynkrone drivaren kan koplast til [hio](https://atomgit.com/net3/hio).

## Bruk og grensesnitt

```rust
//! Demonstrerer konstruksjon og rundtur-koding/dekoding av `LinkAddr` og `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Etter koding blir ho dekoda frå same buffer, og adressa skal bli fullstendig gjenoppretta
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Statisk metainformasjon blir fylt ut éin gong ved binding av koblinga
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

### `LinkAddr` og `LinkMeta`

`LinkAddr` nyttar eit uniformt oppsett for å representere ulike koblingsadresser: `kind`, `port_hint`, 16 byte `ip` (IPv4 blir lagra som `::ffff:a.b.c.d`) og `scope_id`, og blir koda med fast lengd til `ADDR_WIRE_LEN` byte.

`unspec(kind)` genererer ei plasshaldaradresse; `loopback_v4(port)` konstruerer ein IPv4-tilbakekoplingsadresse på `127.0.0.1`, til bruk i testar og tilbakekopingsbenchmarkar; `from_socket_addr` / `from_tcp_addr` konstruerer frå `SocketAddr`; `to_socket_addr` returnerer berre resultat for UDP-/TCP-adresser; `is_v4_mapped` avgjer IPv4-mappingsprefikset.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` avgjer om ei adresse er globalt ruterbar, og utelèt private nett, CGNAT, Fake-IP, tilbakekopling, link-lokale adresser og dokumentasjonsadresser; `mpath-pubip` og `mpath-doh` nyttar same vurdering.

`LinkMeta` er ei skildring som ikkje endrar seg etter binding: koblingsnummer `id`, type `kind`, kapasitetar `caps`, maks pakkestorleik `mtu`, største tal GSO-segment `gso_max_seg` og lokaladresse `local`.

### Valbar IP-koding og -dekoding

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` kodar valfrie IPv4-/IPv6-endepunkt med ein 1-byte familieteknar (`0` / `4` / `6`) + 4/16 byte adresse, til gjenbruk i kontrollplanmeldingane til `bbb` og `msync`.

### `LinkKind` og `LinkCaps`

`LinkKind` dekkjer `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` og `Custom`; `is_udp` / `is_tcp` / `is_socket` blir brukte til forgreining.

`LinkCaps` er ein `u16` med kapasitetsbitar:

- `BATCH_SEND` / `BATCH_RECV`: batchhandsaming av sending og mottaking.
- `GSO` / `GRO`: avlasting av segmentering ved sending og samling ved mottaking.
- `ECN`: ECN-markeringar kan lesast og skrivast.
- `IPV6`: IPv6-kobling.
- `LOCAL_ONLY`: berre tilgjengeleg på denne maskina.
- `RELIABLE_STREAM`: påliteleg og ordna straumberar, hoppar over pakkebasert omsending og overbelastningskontroll.
- `MULTIPLEX_RELAY`: reléformat som multipleksar rammer.
- `MAY_FRAGMENT`: kan ikkje garantere at det ikkje blir fragmentert, hoppar over MTU-sondering oppover.

### `RxMeta`

Metainformasjon ved fullført mottaking: `len` gyldige byte, `src` motpartadresse, `gso_seg` tal samla segment, `ecn` ECN-bit, `head` startoffset for klartekst og `buf_idx` sporindeks. `plain` konstruerer standardverdien utan avlastingsinformasjon.

### `AsyncLink` og `OwnedBuf`

`OwnedBuf` er ein eigarskapsabstraksjon for bufrar frå ein bufferpool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (returnerer `false` når kapasiteten ikkje held), `truncate`, `capacity` og valfrie `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementerer dette trekket.

`AsyncLink<B: OwnedBuf>` bind seg ikkje til noka køyretid, og framtidsverdiar som blir returnerte, har ikkje `Send`-avgrensing:

- `meta`: returnerer `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: sender og mottar, og leverer deretter tilbake bufferen; returnerer `(resultat, buf)`.
- `recv_meta_from(buf)`: med `RxMeta`; `recv_meta_bytes` mottar direkte inn i `BytesMut`, og backendar som ikkje støttar dette, returnerer `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ikkje-blokkerande hurtigstiar; `None` tyder `WouldBlock` eller manglande støtte.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserverer hovudplass, pakkar inn på staden og sender ein førebudd buffer.
