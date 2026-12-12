# Geen tydstroomdata-pakketskakel nie

Definieer vir die transmissielaag 'n skakelmodel wat losgekoppel is van soketimplementasies: `LinkAddr` / `LinkMeta` beskryf adresse, MTU en vermoëns, terwyl `AsyncLink` / `OwnedBuf` asynchrone oordrag en ontvangs met teruggawe van eienaarskap beskryf.

Die veelroete-enjin kies skakels volgens `LinkAddr` en bepaal volgens `LinkCaps` of dit batchverwerking, GSO, ECN en MTU-ondersoek moet gebruik; dit hoef nie te weet of die onderliggende laag UDP, TCP, 'n deurskakelaar of 'n geheue-lus is nie.

Die lynformaat word deur [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) geïmplementeer; die asynchrone drywer kan met [hio](https://atomgit.com/net3/hio) gekoppel word.

## Gebruik en koppelvlakke

```rust
//! Toon hoe om `LinkAddr` en `LinkMeta` te konstrueer en heen-en-weer te kodeer en te ontkodeer.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Na kodeer moet die adres, wanneer dit uit dieselfde buffer ontkodeer word, volledig herstel word.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Vul statiese metagegewens eenmalig in wanneer die skakel gekoppel word.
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

`LinkAddr` gebruik 'n eenvormige uitleg om verskillende skakeladresse voor te stel: `kind`, `port_hint`, 16 grepe `ip` (IPv4 word as `::ffff:a.b.c.d` gestoor) en `scope_id`; dit word met 'n vaste lengte van `ADDR_WIRE_LEN` grepe gekodeer.

`unspec(kind)` genereer 'n plekhoueradres; `loopback_v4(port)` konstrueer 'n IPv4-lusadres van `127.0.0.1` vir toetsing en lus-benaderings; `from_socket_addr` / `from_tcp_addr` konstrueer dit uit `SocketAddr`; `to_socket_addr` gee slegs vir UDP/TCP-adresse 'n resultaat terug; `is_v4_mapped` bepaal of die adres 'n IPv4-omkappingsvoorvoegsel het.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` bepaal of die adres wêreldwyd roeteerbaar is, deur private netwerke, CGNAT, Fake-IP, lus-, skakelplaaslike en dokumentasie-adresse uit te sluit; `mpath-pubip` en `mpath-doh` hergebruik hierdie beoordeling.

`LinkMeta` is 'n beskrywing wat ná koppeling nie meer verander nie: die skakel-ID `id`, tipe `kind`, vermoëns `caps`, maksimum grootte per pakket `mtu`, maksimum GSO-segmente `gso_max_seg` en die plaaslike adres `local`.

### Opsionele IP-kodering en -ontkodering

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` gebruik 'n 1-greep-familiekenmerk (`0` / `4` / `6`) plus 4/16 grepe se adreskodeer om opsionele IPv4/IPv6-eindpunte voor te stel; dit word hergebruik deur die beheervlakberigte van `bbb` en `msync`.

### `LinkKind` en `LinkCaps`

`LinkKind` dek `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` en `Custom`; `is_udp` / `is_tcp` / `is_socket` word vir vertakking gebruik.

`LinkCaps` is 'n `u16`-veld met vermoënvlaggies:

- `BATCH_SEND` / `BATCH_RECV`: Batchverwerking vir oordrag en ontvangs.
- `GSO` / `GRO`: Segmentaflaai vir oordrag en samesmelting vir ontvangs.
- `ECN`: ECN-vlaggies kan gelees en geskryf word.
- `IPV6`: 'n IPv6-skakel.
- `LOCAL_ONLY`: Slegs plaaslik beskikbaar.
- `RELIABLE_STREAM`: 'n Betroubare, geordende stroomdraer; pakketvlakheroordrag en oordragsbeheer word oorgeslaan.
- `MULTIPLEX_RELAY`: Deurskakelgebruik van raamformate.
- `MAY_FRAGMENT`: Fragmentasie kan nie uitgesluit word nie; MTU-ondersoek na bo word oorgeslaan.

### `RxMeta`

Metagegewens ná ontvangs: `len` is die aantal geldige grepe, `src` is die teenkantadres, `gso_seg` is die aantal saamgevoegde segmente, `ecn` is die ECN-vlag, `head` is die beginverskuiwing van die onversleutelde data en `buf_idx` is die gleufindeks. `plain` konstrueer die verstekwaarde sonder aflaai-inligting.

### `AsyncLink` en `OwnedBuf`

`OwnedBuf` is 'n eienaarskapsabstraksie vir gebundelde buffers: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (gee `false` terug wanneer die kapasiteit onvoldoende is), `truncate`, `capacity`, asook opsionele `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementeer reeds hierdie kenmerk.

`AsyncLink<B: OwnedBuf>` bind nie aan die tydstroom nie; die teruggegee future het geen `Send`-beperking nie:

- `meta`: Gee `&LinkMeta` terug.
- `send_to(dst, buf)` / `recv_from(buf)`: Gee die buffer ná oordrag of ontvangs terug; gee `(resultaat, buf)` terug.
- `recv_meta_from(buf)`: Gee `RxMeta` saam terug; `recv_meta_bytes` ontvang direk in `BytesMut`; agterkante wat dit nie ondersteun nie, gee `Unsupported` terug.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: Nie-blokkerende vinnige paaie; `None` dui `WouldBlock` of nie-ondersteuning aan.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: Reserveer kopruimte, verpak ter plekke en stuur reeds voorbereide buffers.
