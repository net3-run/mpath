# Multipath-transportadaptatielaag op basis van hio

`mpath-hio` koppelt de sans-I/O-sessies van [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) aan de [hio](https://atomgit.com/net3/hio)-runtime.

Eén reactortak bezit de sessiestate; enkele verzend- en ontvangstaakjes aandrijven de onderliggende schakels. Aanroepers in andere threads communiceren met de reactor via begrenste shard-handles. Deze crate is uitsluitend een adaptatielaag: zero-copy pagemap, UDP/TCP-carriers, gedeelde poortmultiplexing en punch-hosts — de hio-runtime en -scheduling worden niet opnieuw geïmplementeerd.

## Prestatiesvergelijking

${ ./bench/overview.md }

## Gebruik en interfaces

```rust
//! Demo: opzetten van een dubbel-schakel UDP multipath-sessie op de hio-runtime en een stream overdragen.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server-bindt twee UDP-schakels op poort 0; de poorten worden pas daadwerkelijk in gebruik genomen na accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Client-bindt twee schakels op hetzelfde adres en legt twee symmetrische paden aan naar het daadwerkelijke adres van de server
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Open een geordende high-speed stream en sluit de schrijfrichting onmiddellijk na verzending met FIN
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Ontvangen {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Volledige code zie [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` en `LocalSlabPool`

`SlabPage` is een hergebruikbare page uit de thread-lokale arena; `SLAB_CAP` bedraagt 2 KiB. Hij implementeert `mpath_link::OwnedBuf` en registreert gereserveerde ruimte via een kop-cursor:

- `clear` / `copy_from` / `try_copy_from`: hetzelfde geheugengebied hergebruiken om inhoud te herschrijven.
- `reserve_head` / `advance` / `unadvance`: header in-place toevoegen of weghalen op de schakel, zonder de payload te verplaatsen.
- `prepare_for_rx` / `prepare_len`: lengte en schrijfbare interval voorbereiden vóór ontvangst.

`LocalSlabPool::new(prealloc)` preallokeert de arena, `take` pakt de standaardpage, `take_for(cap)` pakt de kleinste page die `cap` kan bevatten; een `SlabPage` wordt bij `Drop` onmiddellijk teruggegeven aan de pool, en `trim_idle_rss` geeft lege fysische pages terug aan het systeem.

### UDP- en TCP-carriers

`HioUdpLink` verpakt een geoptimaliseerde UDP-socket en implementeert `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: een enkele socket of een sequentiële poortpool.
- `bind_reuse_port`: dezelfde poort delen tussen multicore-workers, met verdeling per stream door de kernel.
- Bij constructie worden GSO en Linux `UDP_GRO` gedetecteerd; `with_mtu` overschrijft de aangekondigde pad-MTU.
- `set_ttl` stelt de IPv4-TTL of IPv6-hopcount in; `set_ecn` schakelt de uitgaande ECN-markering in of uit.

`TcpLink` biedt een betrouwbare stream met framing van `[u16_be lengte | payload]`, declareert `LinkCaps::RELIABLE_STREAM` en ondersteunt geframed verzenden en ontvangen via een gereserveerde header van 2 bytes en een zero-copy `BytesMut`-adaptorbuffer (biedt daarnaast `recv_frame_bytes_mut` om direct een beheersbare `BytesMut`-frame uit te snijden). `connect` legt de verbinding tot stand, `connect_reuse` en `sim_open_reuse` ondersteunen TCP simultaneous open, `TcpListener::bind` en `accept` accepteren verbindingen. `TcpError` en `TcpResult` bundelen fouten.

### `HioMpConn` en `HioMpListener`

`HioMpConn` is een connectiehandle voor één sessie; de onderliggende reactor blijft draaien tot de sessie wordt gesloten:

- `connect(link_li, peer_addr_li, cfg)`: client-dialt; paden worden per `(link, peer_addr)`-paar opgezet.
- `listen(link_li, cfg)`: server-maakt een sessie op een reeds gebonden schakel.
- `from_punched(role, path_li, cfg)`: gebruikt direct een `PunchedPath` uit het punch-proces, met een één-op-één-mapping tussen lokaal en remote.
- `handle()`: geeft een `&MpShardHandle` voor cross-core workers.
- `local_addr_li()`: bindadres van de onderliggende schakel.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: paden in een draaiende sessie hot-adden.
- `path_delivered_li()` / `path_rx_byte_li()`: per pad de geaccumuleerde ackte / RX-bytes.
- `telemetry()`: een niet-bezittende telemetrieleeshandle.
- `into_handle()`: consumeert de handle en neemt de `MpShardHandle` mee voor verplaatsing tussen threads.

`HioMpListener::plan(addr, port_cnt, cfg)` registreert alleen het bindplan; bij `accept` worden de poorten binnen de hio-runtime gebonden en wordt een server-side `HioMpConn<HioUdpLink>` teruggegeven; `plan_addr_li` stelt hergebruik van een specifiek adres mogelijk.

### Gedeelde sessiehandle `MpSessionHandle`

Zowel `HioMpConn` als `MuxSessionHandle` hergebruiken `MpSessionHandle` via `Deref`, zodat stream-, datagram-, handshakel- en statistiekmethoden maar één keer worden geïmplementeerd:

- `open_stream` / `send` / `recv`: betrouwbare stream.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: onbetrouwbare datagrams.
- `close`: nette sluiting.
- `wait_established` / `is_established`: wachten op of controleren of de handshakel voltooid is.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistieken en padsnapshot.
- `handle()`: geeft de `MpShardHandle`.

### `MpShardHandle`

Begrenste handle tussen cross-core coroutines en de reactor, met ondersteuning voor `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram-verzending/-ontvangst en `close`. Voorkomt dat `Rc<RefCell<_>>`-sessiestate het reactordraad verlaat.

### `HioMpMux` en `MuxSessionHandle`

`HioMux` multiplexeert een gedeelde UDP-poort en een TCP-listen-poort op basis van versleutelde sessie-ID:

- `new(udp_li, tcp_listener_li)`: start een single-threaded multiplexer.
- `register(key, cfg)`: registreert een sessie met een `ObfsKey` en geeft een `MuxSessionHandle` terug.
- `attach_udp_link` / `attach_tcp_link`: koppelt roaming- of fallback-carriers aan een bestaande sessie.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: beheervlakqueries.
- `send_punch`: zendt versleutelde punch-pakken uit via de gedeelde UDP-socket.
- `dial_mux_tcp`: dialt naar de gedeelde TCP-listen-poort van de tegenpartij en voltooikt de authenticatie.

`MuxSessionHandle` is een geregistreerde sessiehandle binnen `HioMpMux`:

- `session_id()`: registratienummer van de sessie.
- `path_cnt()`: huidig aantal via de multiplexer geregistreerde paden.
- Overige stream-, datagram-, handshakel- en statistiekmethoden worden via `Deref` hergebruikt uit `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` en `tcp_rx_cap` leveren de aanbevolen serverconfiguratie.

### Punch-hosts

`HioPunchHost` implementeert `PunchHost` uit [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) en biedt UDP-binding, poortpool, TCP-gelijkopen, slaap- en klokfuncties, waardoor punch-strategieën direct op echte sockets kunnen draaien.

`ObfsPunchHost::new(key, dir_client)` voegt daarbovenop een [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-laag, zodat alle punch-strategieën transparant over een versleutelde schakel werken; `new_aead256` gebruikt een richting-afhankelijke AES-256-GCM-sleutel.

### Gerelateerde crates

- [hio](https://atomgit.com/net3/hio): onderliggende completion-based asynchrone runtime en sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): multipathprotocol-statemachine.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): schakelabstractie en buffertraits.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): versleuteling en AEAD-omhulling.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): punch-strategieën en coördinatie.

## Prestatietestdetails

${ ./bench/detail.md }
