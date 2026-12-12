# Datagramska povezava brez izvajalnega okolja

Za transportni sloj je opredeljen model povezave, ločen od implementacije vtičnic: `LinkAddr` / `LinkMeta` opisujeta naslov, MTU in zmogljivosti, `AsyncLink` / `OwnedBuf` pa opisujeta asinhrono pošiljanje in sprejemanje z vračanjem lastništva.

Večpotni mehanizem izbira povezavo po `LinkAddr` in po `LinkCaps` odloča o skupinski obdelavi, GSO, ECN in zaznavanju MTU; pri tem mu ni treba vedeti, ali je osnova UDP, TCP, rele ali pomnilniška povratna zanka.

Oblika zapisa na žici je implementirana v [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); asinhroni gonilnik se lahko poveže z [hio](https://atomgit.com/net3/hio).

## Uporaba in vmesniki

```rust
//! Prikaz konstruiranja in povratnega kodiranja/dekodiranja `LinkAddr` in `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Po kodiranju se dekodira iz istega medpomnilnika; naslov se mora v celoti obnoviti.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Pri vezavi povezave se enkrat vnesejo statične metapodatke.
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

### `LinkAddr` in `LinkMeta`

`LinkAddr` z enotno razporeditvijo predstavlja različne naslove povezav: `kind`, `port_hint`, 16-bajtni `ip` (IPv4 se shrani kot `::ffff:a.b.c.d`) in `scope_id`; kodira se v fiksno dolžino `ADDR_WIRE_LEN` bajtov.

`unspec(kind)` ustvari nadomestni naslov; `loopback_v4(port)` sestavi IPv4 povratni naslov povezave `127.0.0.1` za teste in povratne referenčne meritve; `from_socket_addr` / `from_tcp_addr` ga sestavita iz `SocketAddr`; `to_socket_addr` vrne rezultat le za naslove UDP/TCP; `is_v4_mapped` preverja predpono preslikave IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ugotavljajo, ali je naslov globalno usmerljiv, pri čemer izključujejo zasebna omrežja, CGNAT, Fake-IP, povratne naslove, povezave lokalnega omrežja in dokumentacijske naslove; `mpath-pubip` in `mpath-doh` ponovno uporabljata to preverjanje.

`LinkMeta` je opis, ki se po vezavi ne spreminja več: številka povezave `id`, vrsta `kind`, zmogljivosti `caps`, zgornja meja posameznega paketa `mtu`, največje število segmentov GSO `gso_max_seg` in lokalni naslov `local`.

### Izbirno kodiranje in dekodiranje IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` z 1-bajtno oznako družine (`0` / `4` / `6`) in 4/16-bajtnim naslovom kodirata izbirne končne točke IPv4/IPv6; to se ponovno uporablja v nadzornih sporočilih `bbb` in `msync`.

### `LinkKind` in `LinkCaps`

`LinkKind` zajema `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` in `Custom`; `is_udp` / `is_tcp` / `is_socket` se uporabljajo za razvejanje.

`LinkCaps` je `u16` z bitnimi zastavicami zmogljivosti:

- `BATCH_SEND` / `BATCH_RECV`: skupinsko pošiljanje in sprejemanje.
- `GSO` / `GRO`: razbremenitev segmentiranja pri pošiljanju in združevanje pri sprejemanju.
- `ECN`: branje in pisanje oznak ECN.
- `IPV6`: povezava IPv6.
- `LOCAL_ONLY`: na voljo samo na lokalnem računalniku.
- `RELIABLE_STREAM`: zanesljiv in urejen prenos toka; preskoči ponovno pošiljanje na ravni paketov in nadzor natrpanosti.
- `MULTIPLEX_RELAY`: oblika okvirjev z multipleksiranjem prek releja.
- `MAY_FRAGMENT`: brez zagotovila, da ne bo fragmentacije; preskoči zaznavanje MTU navzgor.

### `RxMeta`

Metapodatki ob končanem sprejemu: `len` število veljavnih bajtov, `src` naslov nasprotne strani, `gso_seg` število združenih segmentov, `ecn` bit ECN, `head` začetni odmik odprtega besedila in `buf_idx` indeks reže. `plain` sestavi privzeto vrednost brez informacij o razbremenitvi.

### `AsyncLink` in `OwnedBuf`

`OwnedBuf` je abstrakcija lastništva nad medpomnilniki iz sklada: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ob nezadostni zmogljivosti vrne `false`), `truncate`, `capacity` ter neobvezne `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` že implementira to značilnost.

`AsyncLink<B: OwnedBuf>` ni vezan na izvajalno okolje; vrnjeni future nima omejitve `Send`:

- `meta`: vrne `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: po pošiljanju oziroma sprejemu vrne medpomnilnik; vrne `(rezultat, buf)`.
- `recv_meta_from(buf)`: priloži `RxMeta`; `recv_meta_bytes` sprejme neposredno v `BytesMut`, nepodprti zaledni sistemi pa vrnejo `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: neblokirne hitre poti; `None` pomeni `WouldBlock` ali nepodprto.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervacija začetnega prostora, zapiranje na mestu in pošiljanje že pripravljenega medpomnilnika.
