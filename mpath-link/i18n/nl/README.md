# Datapacketverbindingen zonder runtime-data

Definieert voor de transportlaag een linkmodel dat losgekoppeld is van de socket-implementatie: `LinkAddr` / `LinkMeta` beschrijven het adres, de MTU en de mogelijkheden, terwijl `AsyncLink` / `OwnedBuf` de asynchrone verzending en ontvangst met teruggave van eigendom beschrijven.

De multipath-engine selecteert de link op basis van `LinkAddr` en bepaalt op basis van `LinkCaps` de batchverwerking, GSO, ECN en MTU-sondering. Het hoeft niet te weten of de onderliggende laag UDP, TCP, een relay of een geheugensloop is.

Het draadformaat wordt geïmplementeerd in [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); de asynchrone driver kan worden aangesloten op [hio](https://atomgit.com/net3/hio).

## Gebruik en interface

```rust
//! Demonstreert het construeren en het heen-en-weer coderen en decoderen van `LinkAddr` en `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Na codering en decodering vanuit dezelfde buffer moet het adres volledig worden hersteld
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Bij het binden van een link wordt de statische metainformatie in één keer ingevuld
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

### `LinkAddr` en `LinkMeta`

`LinkAddr` gebruikt een uniforme indeling om verschillende linkadressen weer te geven: `kind`, `port_hint`, 16 bytes `ip` (IPv4 wordt opgeslagen als `::ffff:a.b.c.d`) en `scope_id`. De vaste-lengte codering beslaat `ADDR_WIRE_LEN` bytes.

`unspec(kind)` genereert een tijdelijk adres; `loopback_v4(port)` construeert een IPv4-loopbackadres op `127.0.0.1` voor tests en loopback-benchmarks; `from_socket_addr` / `from_tcp_addr` construeren een adres vanuit een `SocketAddr`; `to_socket_addr` geeft alleen een resultaat terug voor UDP/TCP-adressen; `is_v4_mapped` controleert op een IPv4-mappingsprefix.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` bepalen of een adres wereldwijd routeerbaar is, waarbij privéveld, CGNAT, Fake-IP, loopback, link-lokaal en documentatieadressen worden uitgesloten; `mpath-pubip` en `mpath-doh` hergebruiken deze checks.

`LinkMeta` is een beschrijving die na binding niet meer verandert: het linknummer `id`, het type `kind`, de mogelijkheden `caps`, de maximale pakketgrootte `mtu`, het maximale aantal GSO-segmenten `gso_max_seg` en het lokale adres `local`.

### Optionele IP-codering/decodering

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` gebruiken een 1-byte-familieteken (`0` / `4` / `6`) + 4/16 bytes adres om optionele IPv4/IPv6-eindpunten te coderen, ter hergebruik in de control-plane-berichten van `bbb` en `msync`.

### `LinkKind` en `LinkCaps`

`LinkKind` omvat `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` en `Custom`; `is_udp` / `is_tcp` / `is_socket` dienen voor vertakking.

`LinkCaps` is een `u16`-bitveld voor mogelijkheden:

- `BATCH_SEND` / `BATCH_RECV`: batchgewijs verzenden en ontvangen.
- `GSO` / `GRO`: segmentatie-unloading bij verzending en aggregatie bij ontvangst.
- `ECN`: ECN-markeringen kunnen worden gelezen en geschreven.
- `IPV6`: IPv6-link.
- `LOCAL_ONLY`: alleen lokaal beschikbaar.
- `RELIABLE_STREAM`: betrouwbaar en geordend stroommedium; pakketniveau-retransmissie en congestiebeheer worden overgeslagen.
- `MULTIPLEX_RELAY`: relay-frameformaat met multipleksing.
- `MAY_FRAGMENT`: fragmentatie kan niet worden uitgesloten; MTU-sondering naar boven wordt overgeslagen.

### `RxMeta`

Metainformatie bij ontvangstvoltooiing: `len` voor het aantal geldige bytes, `src` voor het adres van de tegenpartij, `gso_seg` voor het aantal geaggregeerde segmenten, `ecn` voor de ECN-bit, `head` voor de offset van het begin van de onversleutelde data en `buf_idx` voor de slotindex. `plain` construeert een standaardwaarde zonder unloading-informatie.

### `AsyncLink` en `OwnedBuf`

`OwnedBuf` is een eigendomsabstractie voor gepoolde buffers: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (geeft `false` terug bij onvoldoende capaciteit), `truncate`, `capacity`, en optioneel `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementeert dit trait al.

`AsyncLink<B: OwnedBuf>` bindt niet aan runtime; de geretourneerde future heeft geen `Send`-beperking:

- `meta`: geeft `&LinkMeta` terug.
- `send_to(dst, buf)` / `recv_from(buf)`: geven na verzending/ontvangst de buffer terug en retourneren `(resultaat, buf)`.
- `recv_meta_from(buf)`: ontvangt `RxMeta` mee; `recv_meta_bytes` leest direct in een `BytesMut`; backends die dit niet ondersteunen retourneren `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: niet-blokkerende snelle paden; `None` duidt op `WouldBlock` of onondersteuning.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserveren van kopruimte, inkapselen ter plaatse en het verzenden van reeds voorbereide buffers.
