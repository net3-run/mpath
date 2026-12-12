# Ingen løbetidsdataforbindelser

Definer en forbindelsesmodel for transportlaget, der er uafhængig af sokkelimplementeringen: `LinkAddr` / `LinkMeta` beskriver adresse, MTU og kapaciteter, mens `AsyncLink` / `OwnedBuf` beskriver asynkron sendning og modtagelse med overdragelse af ejerskab.

Multipath-motoren vælger forbindelser ud fra `LinkAddr` og beslutter batchbehandling, GSO, ECN og MTU-sondering ud fra `LinkCaps`. Den behøver ikke kende til, om underlaget er UDP, TCP, en relay eller en hukommelsesloopback.

Linjeformatet implementeres af [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); den asynkrone driver kan kobles til [hio](https://atomgit.com/net3/hio).

## Brug og grænseflader

```rust
//! Demonstrerer konstruktion samt kodning og afkodning frem og tilbage af `LinkAddr` og `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Efter kodning skal adressen kunne afkodes fuldstændigt fra den samme buffer
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Ved binding af en forbindelse udfyldes statisk metadata én gang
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

`LinkAddr` repræsenterer forskellige forbindelsesadresser med et ensartet layout: `kind`, `port_hint`, 16 bytes `ip` (IPv4 gemmes som `::ffff:a.b.c.d`) og `scope_id`. Den faste kodning er `ADDR_WIRE_LEN` bytes.

`unspec(kind)` genererer en pladsholderadresse; `loopback_v4(port)` konstruerer en IPv4-loopback-adresse på `127.0.0.1` til test og benchmarking af loopback; `from_socket_addr` / `from_tcp_addr` konstruerer adresser ud fra `SocketAddr`; `to_socket_addr` returnerer kun et resultat for UDP/TCP-adresser; `is_v4_mapped` afgør, om der er et IPv4-mappingspræfiks.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` afgør, om en adresse er globalt routbar, idet private netværkssegmenter, CGNAT, Fake-IP, loopback, link-local og dokumentationsadresser udelades; `mpath-pubip` og `mpath-doh` genbruger denne vurdering.

`LinkMeta` er en beskrivelse, der ikke ændres efter binding: forbindelses-ID `id`, type `kind`, kapaciteter `caps`, maksimal pakkestørrelse `mtu`, maksimalt antal GSO-segmenter `gso_max_seg` og lokal adresse `local`.

### Valgfri IP-kodning og -afkodning

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` bruger en 1-byte familietekener (`0` / `4` / `6`) + 4/16 bytes adressekodning til valgfrit at repræsentere IPv4/IPv6-slutpunkter. Dette genbruges i kontrolplanebeskeder fra `bbb` og `msync`.

### `LinkKind` og `LinkCaps`

`LinkKind` omfatter `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` og `Custom`; `is_udp` / `is_tcp` / `is_socket` bruges til forgrening.

`LinkCaps` er kapacitetsbitte i en `u16`:

- `BATCH_SEND` / `BATCH_RECV`: batchvis sendning og modtagelse.
- `GSO` / `GRO`: segmenteringsaflastning ved sendning og aggregering ved modtagelse.
- `ECN`: ECN-markeringer kan læses og skrives.
- `IPV6`: IPv6-forbindelse.
- `LOCAL_ONLY`: kun tilgængelig lokalt.
- `RELIABLE_STREAM`: pålidelig og ordnet strømtransport, som springer pakkeniveau-genudsendelse og overbelastningskontrol over.
- `MULTIPLEX_RELAY`: relay med multiplexeret rammformat.
- `MAY_FRAGMENT`: fragmentering kan ikke garanteres undgået; MTU-sondering opad springes over.

### `RxMeta`

Metadata ved modtagelsesafslutning: `len` for gyldige bytes, `src` for modpartens adresse, `gso_seg` for antallet af aggregerede segmenter, `ecn` for ECN-bitte, `head` for startoffsetten i klarteksten og `buf_idx` for slotindekset. `plain` konstruerer en standardværdi uden aflastningsoplysninger.

### `AsyncLink` og `OwnedBuf`

`OwnedBuf` er en ejerskabsabstraktion for puljede buffere: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (returnerer `false`, hvis kapaciteten er utilstrækkelig), `truncate`, `capacity` samt valgfri `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementerer allerede dette interface.

`AsyncLink<B: OwnedBuf>` binder ikke til løbetiden, og de returnerede futures har ingen `Send`-begrænsning:

- `meta`: returnerer `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: returnerer `(resultat, buf)` efter sendning eller modtagelse, hvorefter bufferejerskabet overdrages tilbage.
- `recv_meta_from(buf)`: modtager samtidig `RxMeta`; `recv_meta_bytes` modtager direkte ind i `BytesMut`, og backend, der ikke understøtter det, returnerer `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: ikke-blokerende hurtige stier; `None` betyder `WouldBlock` eller manglende understøttelse.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserverer hovedplads, inkapsler på stedet og sender allerede klargjorte buffere.
