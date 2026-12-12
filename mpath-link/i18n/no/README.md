# Datagramkoblinger uten kjøreavhengighet

Definerer en koblingsmodell for transportlaget som er frikoblet fra sokkelimplementeringen: `LinkAddr` / `LinkMeta` beskriver adresse, MTU og kapasiteter, `AsyncLink` / `OwnedBuf` beskriver asynkron sending og mottak der eierskapet returneres.

Multistimotoren velger koblinger ut fra `LinkAddr` og avgjør batchbehandling, GSO, ECN og MTU-sondering ut fra `LinkCaps`, uten å trenge å vite om underlaget er UDP, TCP, en reléforbindelse eller en minnesløyfe.

Linjeformatet implementeres av [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); den asynkrone drivrutinen kan kobles mot [hio](https://atomgit.com/net3/hio).

## Bruk og grensesnitt

```rust
//! Demonstrerer konstruksjon og toveis kodning/avkodning av `LinkAddr` og `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Etter kodning skal adressen kunne avkodes fullstendig fra samme buffer.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Ved binding av en kobling fylles statisk metadata én gang.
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

`LinkAddr` bruker en enhetlig oppsett for å representere ulike koblingsadresser: `kind`, `port_hint`, 16 byte `ip` (IPv4 lagres som `::ffff:a.b.c.d`) og `scope_id`. Den faste kodingen bruker `ADDR_WIRE_LEN` byte.

`unspec(kind)` genererer en plassholderadresse; `loopback_v4(port)` konstruerer en IPv4-lokkoblingsadresse på `127.0.0.1` for testing og benchmarking av lokkoblinger; `from_socket_addr` / `from_tcp_addr` konstruerer adresser fra `SocketAddr`; `to_socket_addr` returnerer bare et resultat for UDP- og TCP-adresser; `is_v4_mapped` avgjør om IPv4-mappingsprefikset er til stede.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` avgjør om adressen er globalt ruterbar, ved å utelukke private nettverkssegmenter, CGNAT, Fake-IP, lokkoblinger, koblingslokale adresser og dokumentasjonsadresser; `mpath-pubip` og `mpath-doh` gjenbruker denne vurderingen.

`LinkMeta` er en beskrivelse som ikke endres etter binding: koblings-ID `id`, type `kind`, kapasiteter `caps`, maks størrelse per pakke `mtu`, maks antall segmenter for GSO `gso_max_seg` og lokaladresse `local`.

### Valgfri IP-kodning og -avkodning

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` bruker en 1-byte familietag (`0` / `4` / `6`) kombinert med 4/16 byte for å kode valgfrie IPv4-/IPv6-sluttpunkter. Dette gjenbrukes i kontrollplanemeldingene til `bbb` og `msync`.

### `LinkKind` og `LinkCaps`

`LinkKind` omfatter `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` og `Custom`; `is_udp` / `is_tcp` / `is_socket` brukes til forgrening.

`LinkCaps` er en `u16` med kapasitetsbiter:

- `BATCH_SEND` / `BATCH_RECV`: batchbehandling for sending og mottak.
- `GSO` / `GRO`: segmentavlastning ved sending og aggregering ved mottak.
- `ECN`: ECN-flagg kan leses og skrives.
- `IPV6`: IPv6-kobling.
- `LOCAL_ONLY`: bare tilgjengelig lokalt.
- `RELIABLE_STREAM`: pålitelig og ordnet strømtransport; hopper over pakkegjensending og overbelastningskontroll.
- `MULTIPLEX_RELAY`: reléformat for multipleksering.
- `MAY_FRAGMENT`: fragmentering kan ikke garanteres unngås; hopp over MTU-sondering oppover.

### `RxMeta`

Metadata ved fullført mottak: `len` for antall gyldige byte, `src` for motpartens adresse, `gso_seg` for antall aggregerte segmenter, `ecn` for ECN-biten, `head` for forskyvning til begynnelsen av klarteksten og `buf_idx` for sporindeksen. `plain` konstruerer standardverdien uten avlastningsinformasjon.

### `AsyncLink` og `OwnedBuf`

`OwnedBuf` er en eierskapsabstraksjon for bufrer fra en bufferpool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (returnerer `false` hvis kapasiteten er utilstrekkelig), `truncate`, `capacity` samt valgfrie `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementerer allerede dette grensesnittet.

`AsyncLink<B: OwnedBuf>` binder seg ikke til kjøreavhengigheter, og fremtidige verdier som returneres har ingen `Send`-begrensning:

- `meta`: returnerer `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: returnerer bufferen etter sending eller mottak, som `(resultat, buf)`.
- `recv_meta_from(buf)`: mottar `RxMeta` sammen med dataene; `recv_meta_bytes` mottar dataene direkte i en `BytesMut`, og backender som ikke støtter dette, returnerer `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: blokkeringsfrie hurtigstier; `None` betyr `WouldBlock` eller manglende støtte.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserverer plass for header, pakker data på stedet og sender en allerede klargjort buffer.
