# Anpassningslager för multipath-transport baserat på hio

`mpath-hio` ansluter sans-I/O:ns [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)-sessioner till [hio](https://atomgit.com/net3/hio)-körtid.

En reactor-uppgift håller sessionsstatus, flera sänd- och mottagningsuppgifter driver underliggande länkar, och anropare i andra trådar kommunicerar med reactorn via begränsade skivhandtag. Denna crate anpassar enbart: nollkopia-sidpooler, UDP/TCP-bärare, delad portmultiplexering och punch-host, utan att återimplementera hio:s körtid och schemaläggning.

## Prestandajämförelse

${ ./bench/overview.md }

## Användning och gränssnitt

```rust
//! Demonstrerar hur man etablerar en dubbellänks UDP-multipath-session på hio-körtiden och överför en ström.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Servern binder två UDP-länkar på port 0; faktiskt portupptag sker först efter accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klienten binder två länkar på samma adress och etablerar två symmetriska vägar via serverns faktiska adress
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Öppnar en ordnad höghastighetsström, skickar och stänger sedan skrivriktningen omedelbart med FIN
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
    println!("Mottog {} byte", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Komplett kod finns i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` och `LocalSlabPool`

`SlabPage` är en återanvändbar sida från en trådlokal arena; `SLAB_CAP` är 2 KiB. Den implementerar `mpath_link::OwnedBuf` och använder en huvudmarkör för att spara reserverat utrymme:

- `clear` / `copy_from` / `try_copy_from`: återanvänder samma minnesblock för att skriva nytt innehåll.
- `reserve_head` / `advance` / `unadvance`: lägger till respektive avlägsnar huvud på plats i länken utan att flytta lasten.
- `prepare_for_rx` / `prepare_len`: justerar längd och skrivbart intervall innan mottagning.

`LocalSlabPool::new(prealloc)` förallokerar en arena, `take` hämtar en standardsida, `take_for(cap)` hämtar den minsta sida som rymmer `cap`, `SlabPage` återlämnas omedelbart till poolen vid `Drop`, och `trim_idle_rss` lämnar tillbaka fysiska sidor till systemet när poolen är inaktiv.

### UDP- och TCP-bärare

`HioUdpLink` kapslar in en optimerad UDP-socket och implementerar `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: enstaka socket eller sekvensiell portpool.
- `bind_reuse_port`: låter multicore-workers dela samma port, med distribution per flöde i kärnan.
- Detekterar GSO och Linux `UDP_GRO` vid konstruktion; `with_mtu` åsidosätter den tillkännagivna vägens MTU.
- `set_ttl` ställer in IPv4 TTL eller IPv6 hoppräkning; `set_ecn` växlar utåtriktad ECN-markering.

`TcpLink` tillhandahåller en pålitlig ström med `[u16_be längd | nyttolast]`-ramindelning, deklarerar `LinkCaps::RELIABLE_STREAM` och stöder nollkopiering av rambaserad sändning och mottagning via ett 2-byte förbehållet huvud och `hio::buf::ByteBufMut` (tillhandahåller dessutom `recv_frame_bytes_mut` för att direkt skära ut en hanterbar `BytesMut`-ram). `connect` upprättar en anslutning, `connect_reuse` och `sim_open_reuse` stöder TCP simultaneous open, och `TcpListener::bind` samt `accept` tar emot anslutningar. `TcpError` och `TcpResult` sammanfattar fel.

### `HioMpConn` och `HioMpListener`

`HioMpConn` är ett enskilds sessionsanslutningshandtag; underliggande reactor fortsätter att köra tills stängning:

- `connect(link_li, peer_addr_li, cfg)`: klientdial; vägar etableras parvis enligt `(link, peer_addr)`.
- `listen(link_li, cfg)`: servern bygger session på redan bunden länk.
- `from_punched(role, path_li, cfg)`: använder direkt den `PunchedPath` som erhållits genom punch, bibehåller ett-til-en-korrespondens mellan lokal och fjärr.
- `handle()`: erhåller `&MpShardHandle` för multicore worker.
- `local_addr_li()`: underliggande länks bundna adress.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: tillägger vägar till en aktiv session.
- `path_delivered_li()` / `path_rx_byte_li()`: per-väg ackumulerade ackade / RX-byte.
- `telemetry()`: icke-ägande telemetrläsning handtag.
- `into_handle()`: förbrukar handtaget, tar bort `MpShardHandle` för trådövergång.

`HioMpListener::plan(addr, port_cnt, cfg)` registrerar endast en bindningsplan; vid `accept` bindas portarna inom hio-körtiden och serverns `HioMpConn<HioUdpLink>` returneras; `plan_addr_li` kan återanvända en angiven adress.

### Delat sessionshandtag `MpSessionHandle`

`HioMpConn` och `MuxSessionHandle` återanvänder båda `MpSessionHandle` via `Deref`; ström-, datagram-, handskaknings- och statistikmetoder implementeras en gång:

- `open_stream` / `send` / `recv`: pålitlig ström.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: opålitliga datagram.
- `close`: ordningad stängning.
- `wait_established` / `is_established`: väntar på eller frågar om handskakning är slutförd.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistik och vägsnabbbilder.
- `handle()`: erhåller `MpShardHandle`.

### `MpShardHandle`

Begränsat handtag mellan multicore-coroarer och reactor; stödjer `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram sändning/mottagning och `close`. Undviker att ta med `Rc<RefCell<_>>`-sessionsstatus utanför reactor-tråden.

### `HioMpMux` och `MuxSessionHandle`

`HioMpMux` återanvänder delade UDP-portar och en TCP-läckport enligt obfuserat session-ID:

- `new(udp_li, tcp_listener_li)`: startar en trådat multiplexare.
- `register(key, cfg)`: registrerar session med `ObfsKey`, returnerar `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: kopplar en vandrande eller fallback-bärare till en befintlig session.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: administrationsgränssnittsförfrågningar.
- `send_punch`: skickar obfuserat punchupptäckningspaket från den delade UDP-socketen.
- `dial_mux_tcp`: dialar motpartens delade TCP-läckport och slutför autentisering.

`MuxSessionHandle` är ett enskilds sessionshandtag registrerat i `HioMpMux`:

- `session_id()`: registrerade sessionens nummer.
- `path_cnt()`: aktuellt antal vägar registrerade via multiplexaren.
- Övriga ström-, datagram-, handskaknings- och statistikmetoder återanvänder `MpSessionHandle` via `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` och `tcp_rx_cap` anger rekommenderad serverkonfiguration.

### Punch-host

`HioPunchHost` implementerar `PunchHost` från [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), tillhandahåller UDP-bindning, portpool, TCP-samtidig öppning, sömn och klocka, vilket möjliggör punch-strategier direkt på verkliga socketar.

`ObfsPunchHost::new(key, dir_client)` lägger en ytterligare lager av [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ovanpå, vilket gör att alla punch-strategier fungerar transparent på obfuserade länkar; `new_aead256` använder riktningsbaserad AES-256-GCM-nyckel.

### Relaterade crate

- [hio](https://atomgit.com/net3/hio): underliggande fullbaserad asynkron körtid och socketar.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): multipath-protokolls tillståndsmaskin.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): länkabstraktion och buffert trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfusering och AEAD-inpackning.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): punch-strategier och samordning.

## Detaljerad prestandaevaluering

${ ./bench/detail.md }
