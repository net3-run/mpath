# Multipath-transportadapteringslag baseret på hio

`mpath-hio` kobler sans-I-O' [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sessions til [hio](https://atomgit.com/net3/hio) køretid.

En reaktortask holder sessionsstatus, en række afsend- og modtagtasks driver de underliggende links, og tværtråds kaldere kommunikerer med reaktoren via begrænsede shard-håndtag. Dette crate udfører kun adaptering: zero-copy-sidespool, UDP/TCP-bærere, delte portmultiplexering og portslåningsvært, uden at genimplementere hio's køretid og scheduling.

## Ydeevnesammenligning

${ ./bench/overview.md }

## Brug og interface

```rust
//! Demonstrerer oprettelse af en to-link UDP-multipath session på hio-kørertiden og transport af én stream.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Serveren binder to UDP-links på port 0 og optager faktisk port først efter accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klienten binder to links på samme adresse og opretter to symmetriske veje med serverens faktiske adresse
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Åbner én ordnet højhastigheds-stream, sender og sluter umiddelbart skrive-retningen med FIN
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
    println!("Modtaget {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Se komplet kode i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` og `LocalSlabPool`

`SlabPage` er en genbrugsbar side fra en trådspecifik arena, `SLAB_CAP` er 2 KiB. Den implementerer `mpath_link::OwnedBuf` og bruger en hovedcursor til at registrere reserveret plads:

- `clear` / `copy_from` / `try_copy_from`: Genbruger samme hukommelsesblok til at overskrive indhold.
- `reserve_head` / `advance` / `unadvance`: Tilføjer og fjerner hoved in-place på linket uden at flytte payload.
- `prepare_for_rx` / `prepare_len`: Forbereder længde og skriveinterval før modtagelse.

`LocalSlabPool::new(prealloc)` forudtildeler arena, `take` henter standardside, `take_for(cap)` henter den mindste side, der kan rumme `cap`, `SlabPage` tilbagegives umiddelbart til poolen ved `Drop`, `trim_idle_rss` returnerer fysiske sider til systemet ved inaktivitet.

### UDP- og TCP-bærere

`HioUdpLink` indkapsler et tilrettet UDP-socket og implementerer `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: Enkelt socket eller sekventiel portpool.
- `bind_reuse_port`: Deler samme port med multicore workers og overlader til kernen at fordele pr. stream.
- Ved konstruktion opdages GSO og Linux `UDP_GRO`; `with_mtu` overstyrer den annoncerede sti-MTU.
- `set_ttl` sætter IPv4 TTL eller IPv6 hopantal, `set_ecn` skifter udgående ECN-mærkning.

`TcpLink` tilbyder en pålidelig strøm med rammer i formatet `[u16_be længde | payload]`, deklarerer `LinkCaps::RELIABLE_STREAM` og understøtter rammebaseret modtagning og afsendelse via et 2-byte reservede headerfelt samt zero-copy-tilpasning med `BytesMut`-buffere (derudover tilbydes `recv_frame_bytes_mut`, som direkte udskærer kontrollerbare `BytesMut`-rammer). `connect` etablerer forbindelsen, mens `connect_reuse` og `sim_open_reuse` understøtter samtidig TCP-åbning; `TcpListener::bind` og `accept` tager imod forbindelser. `TcpError` og `TcpResult` samler fejlmeddelelser.

### `HioMpConn` og `HioMpListener`

`HioMpConn` er et enkelt-sessionsforbindelseshåndtag, og den underliggende reaktoren fortsætter indtil lukning:

- `connect(link_li, peer_addr_li, cfg)`: Klientopkald, veje oprettes som `(link, peer_addr)`-par.
- `listen(link_li, cfg)`: Serveren etablerer session på allerede bundet link.
- `from_punched(role, path_li, cfg)`: Bruger direkte `PunchedPath` fra portslåning og opretholder en-til-en lokal/remote-korrespondance.
- `handle()`: Henter tværkerne worker' s `&MpShardHandle`.
- `local_addr_li()`: Det underliggende links bundte adresse.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: Tilføjer veje til en kørende session på varmt.
- `path_delivered_li()` / `path_rx_byte_li()`: Akkumulerer acked / RX-bytes pr. vej.
- `telemetry()`: Ikke-egendt telemetry-læsehandtag.
- `into_handle()`: Forbruger håndtaget og henter `MpShardHandle` til tværtrådsflytning.

`HioMpListener::plan(addr, port_cnt, cfg)` registrerer kun bindingsplan, og `accept` binder porte i hio-kørertiden og returnerer server `HioMpConn<HioUdpLink>`; `plan_addr_li` kan genbruge angivet adresse.

### Delte sessionhåndtag `MpSessionHandle`

`HioMpConn` og `MuxSessionHandle` genbruger begge `MpSessionHandle` via `Deref`, så stream-, datagram-, håndtryk- og statistikmetoder kun implementeres én gang:

- `open_stream` / `send` / `recv`: Pålidelig stream.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: Upålidelige datagram.
- `close`: Graciøs lukning.
- `wait_established` / `is_established`: Vent på eller undersøg om håndtryk er fuldført.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: Statistik og sti-snapshots.
- `handle()`: Henter `MpShardHandle`.

### `MpShardHandle`

Begrænset håndtag mellem tværkerne coroutine og reaktoren, understøtter `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram afsendelse/modtagelse og `close`. Undgår at bære `Rc<RefCell<_>>` sessionsstatus ud af reaktortræden.

### `HioMpMux` og `MuxSessionHandle`

`HioMpMux` genbruger delte UDP-porte og én TCP-lætteport pr. obfuseret session-ID:

- `new(udp_li, tcp_listener_li)`: Starter single-thread multiplexer.
- `register(key, cfg)`: Registrerer session med `ObfsKey` og returnerer `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: Montrer vandrende eller fallback-bærere på eksisterende session.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: Forvaltningsfladequeries.
- `send_punch`: Sender obfuseret portslåningsprobe fra delt UDP-socket.
- `dial_mux_tcp`: Opkaller modpartens delte TCP-lætteport og fuldfører autenticering.

`MuxSessionHandle` er `HioMpMux`' s registrerede enkelt-sessionshåndtag:

- `session_id()`: Registreret sessionsnummer.
- `path_cnt()`: Nuværende antal veje registreret gennem multiplexeren.
- Resterende stream-, datagram-, håndtryk- og statistikmetoder genbruges via `Deref` fra `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` og `tcp_rx_cap` giver serveranbefalede konfigurationer.

### Portslåningsvært

`HioPunchHost` implementerer [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)' s `PunchHost` og giver UDP-binding, portpool, TCP-samtidig åbning, søvn og ur, så portslåningsstrategier kan køre direkte på rigtige sockets.

`ObfsPunchHost::new(key, dir_client)` indkapsler et yderligere lag [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), så alle portslåningsstrategier virker transparent på obfuserede links; `new_aead256` bruger retningsspecifik AES-256-GCM-nøgle.

### Relaterede crates

- [hio](https://atomgit.com/net3/hio): Underliggende completion-baseret async køretid og socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Multipath-protokolstatemaskine.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Linkabstraktion og buffer-traits.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): Obfuskering og AEAD-indkapsling.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Portslåningsstrategi og koordination.

## Ydeevneevalueringsdetaljer

${ ./bench/detail.md }
