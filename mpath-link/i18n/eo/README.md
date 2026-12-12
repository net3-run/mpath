# Senrultempa datumrapida ligilo

Por la transporta tavolo difinas ligilan modelon sendependan de la soketa realigo: `LinkAddr` / `LinkMeta` priskribas adreson, MTU kaj kapablojn; `AsyncLink` / `OwnedBuf` priskribas asinkronan sendadon kaj ricevadon per posedrajta redono.

La plurvoja motoro elektas ligilon laŭ `LinkAddr` kaj decidas pri grupigado, GSO, ECN kaj MTU-sputado laŭ `LinkCaps`, sen bezono scii, ĉu la suba tavolo estas UDP, TCP, relajaĵo aŭ memora lokreturo.

La linia formato estas realigita per [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); la asinkrona pelanto povas konektiĝi al [hio](https://atomgit.com/net3/hio).

## Uzo kaj interfacoj

```rust
//! Montras konstruadon kaj reciprokajn kodadon kaj malkodadon de `LinkAddr` kaj `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Post kodado, malkodante el la sama bufero, la adreso devus esti tute restaŭrita.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Dum ligado de la ligilo, plenigu la statikajn metainformojn unufoje.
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

### `LinkAddr` kaj `LinkMeta`

`LinkAddr` uzas unuforman aranĝon por reprezenti diversajn ligilajn adresojn: `kind`, `port_hint`, 16-bajtan `ip` (IPv4 konservita kiel `::ffff:a.b.c.d`) kaj `scope_id`; fikslonge kodata en `ADDR_WIRE_LEN` bajtoj.

`unspec(kind)` generas rezervan adreson; `loopback_v4(port)` konstruas la IPv4-lokreturan adreson `127.0.0.1` por testado kaj lokreturaj benchmarkoj; `from_socket_addr` / `from_tcp_addr` konstruas ĝin el `SocketAddr`; `to_socket_addr` redonas rezulton nur por UDP/TCP-adresoj; `is_v4_mapped` kontrolas IPv4-mapigan prefikson.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` kontrolas, ĉu la adreso estas tutmonde rutebla, ekskludante privatajn retsegmentojn, CGNAT, Fake-IP, lokreturajn, ligil-lokajn kaj dokumentajn adresojn; `mpath-pubip` kaj `mpath-doh` reuzas ĉi tiun kontrolaron.

`LinkMeta` estas priskribo, kiu ne plu ŝanĝiĝas post ligado: ligila identigilo `id`, tipo `kind`, kapabloj `caps`, maksimuma grandeco de unu pakaĵo `mtu`, maksimuma nombro de GSO-segmentoj `gso_max_seg` kaj loka adreso `local`.

### Opcia IP-kodado kaj -malkodado

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` uzas 1-bajan familian markilon (`0` / `4` / `6`) plus 4/16-bajan adreson por kodi opcionan IPv4/IPv6-finan punkton, por ke `bbb` kaj `msync` povu reuzi ĝin en siaj kontrolaj mesaĝoj.

### `LinkKind` kaj `LinkCaps`

`LinkKind` kovras `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` kaj `Custom`; `is_udp` / `is_tcp` / `is_socket` por branĉado.

`LinkCaps` estas `u16`-aj kapablo-bitoj:

- `BATCH_SEND` / `BATCH_RECV`: grupigita sendado kaj ricevado.
- `GSO` / `GRO`: senda segmenta malkarĝo kaj riceva kunigo.
- `ECN`: legeblaj kaj skribeblaj ECN-markoj.
- `IPV6`: IPv6-ligilo.
- `LOCAL_ONLY`: disponebla nur sur la loka maŝino.
- `RELIABLE_STREAM`: fidinda kaj ordigita fluportilo; preterlasas pakaĵ-nivelan retransendon kaj ŝtopkontrolon.
- `MULTIPLEX_RELAY`: relajaĵa plurmiksa kadra formato.
- `MAY_FRAGMENT`: fragmentado ne povas esti garantiate evitata; suprenira MTU-sputado estas preterlasata.

### `RxMeta`

Metainformoj pri ricevofino: `len` por la nombro de validaj bajtoj, `src` por la adreso de la alia flanko, `gso_seg` por la nombro de kunigitaj segmentoj, `ecn` por la ECN-bitoj, `head` por la deplaco de la komenco de la klara teksto kaj `buf_idx` por la fosa indekso. `plain` konstruas dezultan valoron sen malkarĝa informo.

### `AsyncLink` kaj `OwnedBuf`

`OwnedBuf` estas posedrajta abstrakto por buferoj el bufera baseno: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (redonas `false` se la kapacito ne sufiĉas), `truncate`, `capacity`, kaj opcie `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` jam realigas ĉi tiun trajton.

`AsyncLink<B: OwnedBuf>` ne ligiĝas al rultempo; la redonataj estontecoj ne havas la `Send`-limigon:

- `meta`: redonas `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: post sendado aŭ ricevado la bufero estas redonita; redonas `(rezulto, buf)`.
- `recv_meta_from(buf)`: ricevas kun `RxMeta`; `recv_meta_bytes` ricevas rekte en `BytesMut`; nesubtenataj malantaŭaj interfacoj redonas `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: neblokaj rapidaj vojoj; `None` indikas `WouldBlock` aŭ nesubtenon.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: antaŭspaco rezervita, surloka enkapsulado kaj sendado de jam pretigita bufero.
