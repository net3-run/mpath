# Enllaç de datagrames sense temps d'execució

Defineix per a la capa de transport un model d'enllaç desacoblat de la implementació del sòcol: `LinkAddr` / `LinkMeta` descriuen l'adreça, l'MTU i les capacitats; `AsyncLink` / `OwnedBuf` descriuen l'enviament i la recepció asíncrons amb devolució de propietat.

El motor multipath selecciona l'enllaç segons `LinkAddr` i decideix el processament per lots, GSO, ECN i la detecció de l'MTU segons `LinkCaps`, sense necessitat de saber si el nivell inferior utilitza UDP, TCP, un relé o un bucle de memòria.

El format de línia està implementat per [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); els controladors asíncrons es poden connectar a [hio](https://atomgit.com/net3/hio).

## Ús i interfícies

```rust
//! Demostra com construir i codificar/decodificar en ambdós sentits `LinkAddr` i `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Després de codificar-los i decodificar-los des del mateix búfer, les adreces s'han de restaurar completament
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // En enllaçar l'enllaç, s'omplen d'una sola vegada les metainformacions estàtiques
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

### `LinkAddr` i `LinkMeta`

`LinkAddr` utilitza un disseny unificat per representar diferents tipus d'adreces d'enllaç: `kind`, `port_hint`, 16 bytes per a `ip` (IPv4 s'emmagatzema com `::ffff:a.b.c.d`) i `scope_id`; la codificació de longitud fixa ocupa `ADDR_WIRE_LEN` bytes.

`unspec(kind)` genera una adreça de marcador de posició; `loopback_v4(port)` construeix l'adreça d'enllaç de bucle IPv4 `127.0.0.1`, destinada a proves i referències de bucle; `from_socket_addr` / `from_tcp_addr` la construeixen a partir d'un `SocketAddr`; `to_socket_addr` només retorna un resultat per a adreces UDP/TCP; `is_v4_mapped` determina si hi ha el prefix de mapeig IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` determinen si una adreça és encarrilable globalment, exclouent xarxes privades, CGNAT, Fake-IP, bucle, enllaç local i adreces documentals; `mpath-pubip` i `mpath-doh` reutilitzen aquesta lògica.

`LinkMeta` és una descripció immutable un cop vinculada: identificador de l'enllaç `id`, tipus `kind`, capacitats `caps`, límit màxim per paquet `mtu`, nombre màxim de segments GSO `gso_max_seg` i adreça local `local`.

### Codificació/descodificació opcional d'IP

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` codifiquen un punt final IPv4/IPv6 opcional mitjançant un marcador de família d'1 byte (`0` / `4` / `6`) + adreça de 4/16 bytes, de manera que els paquets del pla de control de `bbb` i `msync` el puguin reutilitzar.

### `LinkKind` i `LinkCaps`

`LinkKind` abasta `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` i `Custom`; `is_udp` / `is_tcp` / `is_socket` serveixen per a la desviació condicional.

`LinkCaps` és un camp de bits de capacitats `u16`:

- `BATCH_SEND` / `BATCH_RECV`: enviament i recepció per lots.
- `GSO` / `GRO`: descàrrega de segmentació en enviament i agregació en recepció.
- `ECN`: permet llegir i escriure marcadors ECN.
- `IPV6`: enllaç IPv6.
- `LOCAL_ONLY`: només disponible localment.
- `RELIABLE_STREAM`: transport de flux fiable i ordenat que omet la retransmissió per paquet i el control de congestió.
- `MULTIPLEX_RELAY`: format de trames multiplexades per relleu.
- `MAY_FRAGMENT`: no es pot garantir l'absència de fragmentació; s'omet la detecció ascendent de l'MTU.

### `RxMeta`

Metainformació de recepció completada: `len` indica el nombre de bytes vàlids, `src` l'adreça del remot, `gso_seg` el nombre de segments agregats, `ecn` els bits ECN, `head` el desplaçament inicial del text plan i `buf_idx` l'índex de la ranura. `plain` construeix el valor predeterminat sense informació de descàrrega.

### `AsyncLink` i `OwnedBuf`

`OwnedBuf` és l'abstracció de propietat dels búfers poolitzats: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (retorna `false` si la capacitat no és suficient), `truncate`, `capacity` i, opcionalment, `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` ja implementa aquest tret.

`AsyncLink<B: OwnedBuf>` no està lligat a cap runtime, i el future que retorna no té la restricció `Send`:

- `meta`: retorna `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: després d'enviar o rebre, retornen el búfer i `(resultat, buf)`.
- `recv_meta_from(buf)`: s'hi adjunta `RxMeta`; `recv_meta_bytes` rep directament en un `BytesMut`, i els backends que no ho suporten retornen `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: via ràpida no bloquejant; `None` indica `WouldBlock` o que no és compatible.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: reserven espai de capçalera, segellen in situ i envien búfers ja preparats.
