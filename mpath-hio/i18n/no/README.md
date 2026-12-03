# Multipath-overføringsadapterlag basert på hio

`mpath-hio` kobler sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)-sessjoner til [hio](https://atomgit.com/net3/hio)-kjøringsmiljøet.

En reactor-oppgave holder sesjonsstatus, flere send/mottak-oppgaver driver nedre lag-tjenester, og kaller mellom tråder kommuniserer med reactoren gjennom avgrensede shard-håndtak. Denne crate-en er kun et adapterlag: null-kopieringssidepool, UDP/TCP-bærere, delte porters multiplexing og punding-vert, uten å gjenimplementere hios kjøringsmiljø og scheduling.

## Ytelsesjamføring

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer opprettelse av en dobbelttjenestet UDP-multipathsessjon på hio-kjøringsmiljøet og sending av én strøm.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Serveren binder to UDP-tjenester på port 0, og portene tas faktisk i bruk først ved accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klienten binder to tjenester på samme adresse og etablerer to symmetriske stier ved serverens faktiske adresser
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Åpne en ordnet høyhastighetsstrøm, send og stum skrive-retningen med FIN umiddelbart etter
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
    println!("Mottok {} byte", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Komplett kode finnes i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` og `LocalSlabPool`

`SlabPage` er en gjenbrukbar side fra en trådlokal arena, og `SLAB_CAP` er 2 KiB. Den implementerer `mpath_link::OwnedBuf` og bruker en hodetmarkør for å registrere reservert plass:

- `clear` / `copy_from` / `try_copy_from`: gjenbruker samme minneblokk for å skrive nytt innhold.
- `reserve_head` / `advance` / `unadvance`: legger til og fjerner hode på tjenesten på stedet uten å flytte lasten.
- `prepare_for_rx` / `prepare_len`: forbereder lengde og skriveintervall før mottak.

`LocalSlabPool::new(prealloc)` forhåndstildeler en arena, `take` henter en standardside, `take_for(cap)` henter den minste siden som kan romme `cap`, `SlabPage` returneres umiddelbart til poolen ved `Drop`, og `trim_idle_rss` gir fysiske sider tilbake til systemet når det er ledig.

### UDP- og TCP-bærere

`HioUdpLink` kapsler en justert UDP-socket og implementerer `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: enkelt-socket eller sekvensiell portpool.
- `bind_reuse_port`: deler samme port mellom flerkjerne-arbeidere, og lar kjernen fordele per strøm.
- Ved initialisering detekteres GSO og Linux `UDP_GRO`; `with_mtu` overskriver den annonserte stiens MTU.
- `set_ttl` setter IPv4-TTL eller IPv6-hoppantall, og `set_ecn` slår om utgående ECN-merking.

`TcpLink` tilbyr en pålitelig strøm med rammeinndeling `[u16_be lengde | nyttelast]`, deklarerer `LinkCaps::RELIABLE_STREAM` og støtter nullkopi rammeinndelt sending og mottak via en 2-bytes reservert header og `hio::buf::ByteBufMut` (tilbyr i tillegg `recv_frame_bytes_mut` som skjærer ut en kontrollerbar `BytesMut`-ramme direkte). `connect` oppretter forbindelse, `connect_reuse` og `sim_open_reuse` støtter samtidig TCP-åpning, `TcpListener::bind` og `accept` tar imot tilkoblinger. `TcpError` og `TcpResult` samler feil.

### `HioMpConn` og `HioMpListener`

`HioMpConn` er et tilkoblingshåndtak for en enkelt sesjon; den underliggende reactoren fortsetter å kjøre inntil lukket:

- `connect(link_li, peer_addr_li, cfg)`: klienten ringer, stier etableres parvis etter `(link, peer_addr)`.
- `listen(link_li, cfg)`: serveren oppretter sesjon på allerede bundet tjeneste.
- `from_punched(role, path_li, cfg)`: bruker `PunchedPath` fra punding direkte og holder lokal og fjern ende i én-til-én-samsvar.
- `handle()`: henter `&MpShardHandle` for kjerne-kryssende arbeider.
- `local_addr_li()`: bundet adresse på den underliggende tjenesten.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: legger til stier i en kjørende sesjon ved varmtlegg.
- `path_delivered_li()` / `path_rx_byte_li()`: akkumulerte godkjente / RX-byter per sti.
- `telemetry()`: ikke-gripende telemetri-lesingshåndtak.
- `into_handle()`: konsumerer håndtaket og overtar `MpShardHandle` for trådkryssende flytting.

`HioMpListener::plan(addr, port_cnt, cfg)` registrerer kun bindingsplan; ved `accept` binds portene inne i hio-kjøringsmiljøet og returnerer serverens `HioMpConn<HioUdpLink>`; `plan_addr_li` kan gjenbruke angitte adresser.

### Delt sesjonshåndtak `MpSessionHandle`

Både `HioMpConn` og `MuxSessionHandle` rebruker `MpSessionHandle` gjennom `Deref`; strøm-, datagram-, håndskilte- og statistikkmetoder implementeres kun én gang:

- `open_stream` / `send` / `recv`: pålitelig strøm.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: upålitelige datagrammer.
- `close`: glidende lukking.
- `wait_established` / `is_established`: vent på eller sjekk at håndskilten er fullført.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistikk og stisnapshots.
- `handle()`: henter `MpShardHandle`.

### `MpShardHandle`

Avgrenset håndtak mellom kjerne-kryssende koregninger og reactoren, støtter `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram-sending/mottak og `close`. Unngår å ta `Rc<RefCell<_>>`-sesjonsstatus ut av reaktortråden.

### `HioMpMux` og `MuxSessionHandle`

`HioMpMux` rebruker delt UDP-port og én TCP-lyttende port per forstyrings-sesjons-ID:

- `new(udp_li, tcp_listener_li)`: starter enkelttrådets multiplexer.
- `register(key, cfg)`: registrerer sesjon med `ObfsKey` og returnerer `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: kobler vandrings- eller tilbakefallsbærere til eksisterende sesjon.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: administrasjonsside-forespørsler.
- `send_punch`: sender forstyrte pundingssøkepakker fra den delte UDP-socketen.
- `dial_mux_tcp`: ringer til motpartens delte TCP-lytteport og fullfører autentisering.

`MuxSessionHandle` er et registrert enkelt-sesjonshåndtak inne i `HioMpMux`:

- `session_id()`: registrert sesjonsnummer.
- `path_cnt()`: antall stier registrert gjennom multiplexeren.
- Ovrigte strøm-, datagram-, håndskilte- og statistikkmetoder rebrukes via `Deref` gjennom `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` og `tcp_rx_cap` gir anbefalt serverkonfigurasjon.

### Punding-vert

`HioPunchHost` implementerer `PunchHost` fra [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) og tilbyr UDP-binding, portpool, TCP samtidige åpninger, søvn og klokke, slik at pundingsstrategier kan kjøre direkte på ekte socketter.

`ObfsPunchHost::new(key, dir_client)` pakker et lag [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) rundt dette og lar alle pundingsstrategier jobbe gjennomsiktige på forstyrte tjenester; `new_aead256` bruker rettet AES-256-GCM-nøkkel.

### Relaterte crate-er

- [hio](https://atomgit.com/net3/hio): underliggende fullføringsbasert asynkront kjøringsmiljø og socketter.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): multipath-protokollens tilstandsmaskin.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): tjenesteabstraksjon og buffertrekk.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): forstyring og AEAD-innkapsling.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): pundingsstrategier og koordinering.

## Ytelsesmåling – detaljer

${ ./bench/detail.md }
