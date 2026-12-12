# Collegamenti datagramma senza runtime

Definisce un modello di collegamento per il layer di trasporto, disaccoppiato dall'implementazione socket: `LinkAddr` / `LinkMeta` descrivono indirizzo, MTU e capacità; `AsyncLink` / `OwnedBuf` descrivono invio e ricezione asincroni con restituzione della proprietà.

Il motore multipath seleziona il collegamento in base a `LinkAddr` e decide batch, GSO, ECN e probing del MTU in base a `LinkCaps`, senza dover conoscere se il layer sottostante sia UDP, TCP, relay o loopback in memoria.

Il formato wire è implementato da [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); i driver asincroni possono interfacciarsi con [hio](https://atomgit.com/net3/hio).

## Utilizzo e interfaccia

```rust
//! Dimostra la costruzione e la codifica/decodifica in andata e ritorno di `LinkAddr` e `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Dopo la codifica, decodificando dallo stesso buffer, l'indirizzo deve essere completamente ripristinato
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // All'attacco del collegamento, compilare le metainformazioni statiche in un'unica volta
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

### `LinkAddr` e `LinkMeta`

`LinkAddr` rappresenta vari tipi di indirizzo di collegamento con un layout uniforme: `kind`, `port_hint`, `ip` da 16 byte (IPv4 memorizzato come `::ffff:a.b.c.d`) e `scope_id`, codificato a lunghezza fissa di `ADDR_WIRE_LEN` byte.

`unspec(kind)` genera un indirizzo placeholder; `loopback_v4(port)` costruisce un indirizzo di collegamento loopback IPv4 su `127.0.0.1`, utilizzabile per test e benchmark loopback; `from_socket_addr` / `from_tcp_addr` costruiscono da `SocketAddr`; `to_socket_addr` restituisce un risultato solo per indirizzi UDP/TCP; `is_v4_mapped` verifica il prefisso di mappatura IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` determinano se un indirizzo è globalmente instruttabile, escludendo sottoreti private, CGNAT, Fake-IP, loopback, link-local e indirizzi documentati; `mpath-pubip` e `mpath-doh` riutilizzano queste verifiche.

`LinkMeta` è una descrizione invariante dopo l'attacco: numero di collegamento `id`, tipo `kind`, capacità `caps`, limite per singolo pacchetto `mtu`, numero massimo di segmenti GSO `gso_max_seg` e indirizzo locale `local`.

### Codifica/decodifica IP facoltativa

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` codificano endpoint IPv4/IPv6 facoltativi con 1 byte di indicatore di famiglia (`0` / `4` / `6`) + indirizzo da 4/16 byte, riutilizzabili dai messaggi di piano di controllo di `bbb` e `msync`.

### `LinkKind` e `LinkCaps`

`LinkKind` copre `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` e `Custom`; `is_udp` / `is_tcp` / `is_socket` sono usati per il branching.

`LinkCaps` è una maschera di bit di capacità `u16`:

- `BATCH_SEND` / `BATCH_RECV`: invio e ricezione in batch.
- `GSO` / `GRO`: offloading della segmentazione in invio e aggregazione in ricezione.
- `ECN`: lettura e scrittura dei marcatori ECN.
- `IPV6`: collegamento IPv6.
- `LOCAL_ONLY`: disponibile solo in locale.
- `RELIABLE_STREAM`: vettore di flusso affidabile ed ordinato, salta il retransmission a livello di pacchetto e il controllo di congestione.
- `MULTIPLEX_RELAY`: formato frame relay multiplex.
- `MAY_FRAGMENT`: non è garantito l'assenza di frammentazione, salta il probing MTU verso l'alto.

### `RxMeta`

Metainformazioni di ricezione completata: `len` byte validi, `src` indirizzo del peer, `gso_seg` numero di segmenti aggregati, `ecn` bit ECN, `head` offset di inizio payload in chiaro e `buf_idx` indice dello slot. `plain` costruisce il valore predefinito senza informazioni di offloading.

### `AsyncLink` e `OwnedBuf`

`OwnedBuf` è un'astrazione di proprietà per buffer poolati: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (restituisce `false` se la capacità è insufficiente), `truncate`, `capacity`, oltre a `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` facoltativi. `Vec<u8>` implementa questo trait.

`AsyncLink<B: OwnedBuf>` non è vincolato a un runtime; i future restituiti non hanno il vincolo `Send`:

- `meta`: restituisce `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: restituiscono il buffer dopo invio/ricezione, restituendo `(risultato, buf)`.
- `recv_meta_from(buf)`: restituisce anche `RxMeta`; `recv_meta_bytes` riceve direttamente in `BytesMut`, i backend non supportati restituiscono `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: percorso rapido non bloccante, `None` indica `WouldBlock` o non supportato.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: riservare l'header, incapsulamento in place e invio del buffer già preparato.
