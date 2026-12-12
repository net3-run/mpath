# Datagramtengi án keyrslutíma

Skilgreinir tengimynstur fyrir flutningslagið sem er aðskið frá sökklaútfærslu: `LinkAddr` / `LinkMeta` lýsa netfangi, MTU og eiginleikum; `AsyncLink` / `OwnedBuf` lýsa ósamhliðum sendingu og móttöku með skilningu eignarrétts.

Margleiðavélin velur tengil eftir `LinkAddr` og ákvarðar hópmeðferð, GSO, ECN og MTU-könnun eftir `LinkCaps`, án þess að þurfa að vita hvort undirlagið sé UDP, TCP, milligöngutengi eða minnisflóma.

Línuskiptingin er útfærð með [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); ósamhliða drif getur tengst [hio](https://atomgit.com/net3/hio).

## Notkun og viðmót

```rust
//! Sýnir hvernig á að smíða og kóða/afkóða `LinkAddr` og `LinkMeta` í báðar áttir.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Eftir kóðun skal afkóða úr sömu buffri; netfangið þarf að endurhæfast að fullu.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Við bindingu tengils fylla kyrrstæðum lýsingargögnum í einu sinni.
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

`LinkAddr` notar samræmda uppbyggingu til að tákna ýmsar tegundir tengilnetfanga: `kind`, `port_hint`, 16-bita `ip` (IPv4 er geymt sem `::ffff:a.b.c.d`) og `scope_id`. Fastlengdakóðunin er `ADDR_WIRE_LEN` bitar.

`unspec(kind)` býr til staðgögnanetfang; `loopback_v4(port)` smíðar IPv4-flómatengilnetfang fyrir `127.0.0.1`, til prófana og flóma-mat; `from_socket_addr` / `from_tcp_addr` smíða úr `SocketAddr`; `to_socket_addr` skilar niðurstöðu aðeins fyrir UDP/TCP-netfang; `is_v4_mapped` athugar IPv4-vörpunarforskeyti.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ákvarða hvort netfang sé alþjóðlega beitingjanlegt og útiloka einkanetkerfi, CGNAT, Fake-IP, flóm, tengilabundið og sýnileg netföng; `mpath-pubip` og `mpath-doh` endurnýta þessa athugun.

`LinkMeta` er lýsing sem breytist ekki eftir bindingu: tengilnúmer `id`, tegund `kind`, eiginleikar `caps`, hámarksstærð pakkas `mtu`, hámarksfjöldi GSO-bita `gso_max_seg` og staðbundið netfang `local`.

### Valkvæm IP-kóðun og afkóðun

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` nota 1-bita þáttamerki (`0` / `4` / `6`) + 4/16-bita netfangskóðun til að kóða valkvæma IPv4/IPv6-endapunkta; notuð aftur í stjórnunarpökkum `bbb` og `msync`.

### `LinkKind` og `LinkCaps`

`LinkKind` nær yfir `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` og `Custom`; `is_udp` / `is_tcp` / `is_socket` eru notuð til greiningar.

`LinkCaps` eru `u16`-eiginleikasbítar:

- `BATCH_SEND` / `BATCH_RECV`: hlaðsending og -móttaka.
- `GSO` / `GRO`: afbyrðun bitaskiptingar við sendingu og samþætting við móttöku.
- `ECN`: hægt að lesa og skrifa ECN-merki.
- `IPV6`: IPv6-tengi.
- `LOCAL_ONLY`: aðeins tiltækt á staðnum.
- `RELIABLE_STREAM`: treystanlegt raðað streymisferil; sleppt er endursendingu á pakkastigi og mengunarstýringu.
- `MULTIPLEX_RELAY`: rammamynd fyrir endurnýtingu í milligöngutengi.
- `MAY_FRAGMENT`: ekki er tryggt að engin flísun verði; sleppt er MTU-könnun upp á við.

### `RxMeta`

Lýsingargögn við lokið móttökuferli: `len` fjöldi gildra bíta, `src` netfang mótaðila, `gso_seg` fjöldi samþættra bita, `ecn` ECN-bíti, `head` forskot upphafs ókódunna gagna og `buf_idx` búrtími. `plain` smíðar sjálfgefin gildi án afbyrðunargagna.

### `AsyncLink` og `OwnedBuf`

`OwnedBuf` er eignarréttarútfærsla fyrir búið buff: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (skilar `false` ef rými er ófullnægjandi), `truncate`, `capacity` og valfrjáls `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` hefur þegar útfært þetta einkenni.

`AsyncLink<B: OwnedBuf>` er óháð keyrslutíma; framtíðin sem skiluð er ber enga `Send`-takmörkun:

- `meta`: skilar `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: skila buffri aftur eftir sendingu eða móttöku og skila `(niðurstöðu, buf)`.
- `recv_meta_from(buf)`: skilar `RxMeta` ásamt gögnum; `recv_meta_bytes` lasar gögn beint inn í `BytesMut`, en óstuddir bakendar skila `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: óhindrandi hraðleiðir; `None` táknar `WouldBlock` eða að aðferðin sé ekki studd.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: forvarna pláss fyrir höfuð, umbreytingu á staðnum og sendingu tilbúinna búfa.
