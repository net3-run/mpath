# Legături de dategramă fără timp de rulare

Definește pentru stratul de transport un model de legătură decuplat de implementarea socket-urilor: `LinkAddr` / `LinkMeta` descriu adresa, MTU-ul și capacitățile, iar `AsyncLink` / `OwnedBuf` descriu transmiterea și primirea asincronă prin returnarea proprietății.

Motorul multi-path selectează legătura pe baza `LinkAddr` și decide prelucrarea în loturi, GSO, ECN și detectarea MTU-ului pe baza `LinkCaps`, fără a fi nevoie să știe dacă stratul inferior este UDP, TCP, un relay sau o buclă în memorie.

Formatul de linie este implementat de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); driverul asincron se poate conecta la [hio](https://atomgit.com/net3/hio).

## Utilizare și interfețe

```rust
//! Demonstrează construirea și codificarea/decodificarea dus-întors a `LinkAddr` și `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // După codificare, se decodează din același buffer; adresa ar trebui restaurată în întregime.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // La asocierea legăturii, se completează o singură dată metadatele statice.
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

### `LinkAddr` și `LinkMeta`

`LinkAddr` folosește o structură unificată pentru a reprezenta diverse tipuri de adrese de legătură: `kind`, `port_hint`, 16 octeți `ip` (IPv4 este stocat ca `::ffff:a.b.c.d`) și `scope_id`; codificarea are o lungime fixă de `ADDR_WIRE_LEN` octeți.

`unspec(kind)` generează o adresă placeholder; `loopback_v4(port)` construiește o adresă de legătură de buclă IPv4 `127.0.0.1`, pentru teste și benchmark-uri de buclă; `from_socket_addr` / `from_tcp_addr` construiesc dintr-un `SocketAddr`; `to_socket_addr` returnează un rezultat doar pentru adresele UDP/TCP; `is_v4_mapped` verifică prefixul de mapare IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` verifică dacă adresa este rutabilă global, excluzând segmentele private, CGNAT, Fake-IP, bucla, adresele link-local și cele din documentație; `mpath-pubip` și `mpath-doh` reutilizează acest set de verificări.

`LinkMeta` este o descriere imutabilă după asociere: numărul legăturii `id`, tipul `kind`, capacitățile `caps`, limita maximă pe pachet `mtu`, numărul maxim de segmente GSO `gso_max_seg` și adresa locală `local`.

### Codificare/decodificare opțională IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` folosesc un marker de familie de 1 octet (`0` / `4` / `6`) + 4/16 octeți pentru a codifica opțional endpoint-uri IPv4/IPv6, fiind reutilizat în mesajele de plan de control ale `bbb` și `msync`.

### `LinkKind` și `LinkCaps`

`LinkKind` acoperă `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` și `Custom`; `is_udp` / `is_tcp` / `is_socket` sunt folosite pentru ramificare.

`LinkCaps` este un câmp de biți de capacitate de tip `u16`:

- `BATCH_SEND` / `BATCH_RECV`: transmitere și primire în loturi.
- `GSO` / `GRO`: descărcarea segmentării la transmitere și agregarea la primire.
- `ECN`: marcajele ECN pot fi citite și scrise.
- `IPV6`: legătură IPv6.
- `LOCAL_ONLY`: disponibilă doar pe mașina locală.
- `RELIABLE_STREAM`: transport de flux fiabil și ordonat, omite retransmiterea la nivel de pachet și controlul congestiei.
- `MULTIPLEX_RELAY`: format de cadre multiplexate pentru relay.
- `MAY_FRAGMENT`: nu se poate garanta lipsa fragmentării; se omite detectarea MTU-ului ascendent.

### `RxMeta`

Metadate la finalizarea primirii: `len` numărul de octeți valizi, `src` adresa de la distanță, `gso_seg` numărul de segmente agregate, `ecn` biții ECN, `head` decalajul de început al datelor în clar și `buf_idx` indexul slotului. `plain` construiește valoarea implicită fără informații de descărcare.

### `AsyncLink` și `OwnedBuf`

`OwnedBuf` este o abstracție a proprietății pentru buffer-e dintr-un pool: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (returnează `false` dacă spațiul este insuficient), `truncate`, `capacity`, precum și opțional `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` implementează deja această trăsătură.

`AsyncLink<B: OwnedBuf>` nu se leagă de timpul de rulare, iar future-urile returnate nu au constrângerea `Send`:

- `meta`: returnează `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: după transmitere/primire, se returnează buffer-ul; rezultatul este `(valoare, buf)`.
- `recv_meta_from(buf)`: returnează împreună cu `RxMeta`; `recv_meta_bytes` primește direct într-un `BytesMut`; backend-urile care nu suportă operația returnează `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: căi rapide non-blocante; `None` indică `WouldBlock` sau nesuportare.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: rezervarea spațiului în antet, încapsularea pe loc și transmiterea buffer-ului deja pregătit.
