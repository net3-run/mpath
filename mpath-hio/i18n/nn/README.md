# Tilpassingslag for fleirvegskommunikasjon basert på hio

`mpath-hio` koplar sesjonane i sans-I/O sin [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) til køyremiljøet [hio](https://atomgit.com/net3/hio).

Ei reactor-oppgåve held på sesjonstilstanden, medan fleire innsamlings- og sendeoppgåver driv den underliggjande lenkja. Komponentar som kallast på tvers av trådar, kommuniserer med reactor gjennom avgrensa fragmenthandtak. Denne crate-en gjer berre tilpassingane: ein nullkopierande sidesamling, UDP/TCP-transport, delt portmuling og vertskap for portgjennomslag. Han implementerer ikkje køyremiljøet og planlegginga til hio på nytt.

## Samanlikning av yting

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer korleis ein etablerer ein fleirvegssesjon med to UDP-lenkjer i hio-køyremiljøet og sender ein straum.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Tenaren bind to UDP-lenkjer til port 0 og tek først i bruk porten etter at han har akseptert sambandet
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klienten binder to lenkjer til same adresse og etablerer to symmetriske vegar baserte på dei faktiske adressene til tenaren
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Opnar ein ordna, rask straum, sender dataa og stengjer deretter skrivehaldinga med FIN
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
    println!("Mottatt {} byte", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Den fullstendige koden finst i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` og `LocalSlabPool`

`SlabPage` er ei gjenbrukbar side frå ein trådlokal arena, og `SLAB_CAP` er 2 KiB. Han implementerer `mpath_link::OwnedBuf` og bruker ein markør i hovudet til å halde oversikt over reservert plass:

- `clear` / `copy_from` / `try_copy_from`: skriv over innhaldet ved å gjenbruke same minneområde.
- `reserve_head` / `advance` / `unadvance`: legg til eller tek bort hovuddata på lenkja utan å flytte nyttelasta.
- `prepare_for_rx` / `prepare_len`: ordnar lengda og det skrivbare området før mottak.

`LocalSlabPool::new(prealloc)` førallokerer ein arena. `take` hentar standardsida, medan `take_for(cap)` hentar den minste sida som rommar `cap`. `SlabPage` blir straks returnert til samlinga når han blir droppen, og `trim_idle_rss` gir fysiske sider tilbake til systemet når dei står ledige.

### UDP- og TCP-transport

`HioUdpLink` pakkar inn ein optimalisert UDP-socket og implementerer `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: éin socket eller ei rekkje portar i ei portsamling.
- `bind_reuse_port`: deler same port mellom fleire kjernearbeidarar, slik at kjernen fordelar trafikken etter straum.
- Ved oppretting blir GSO og Linux sin `UDP_GRO` oppdaga. `with_mtu` overskriv den kunngjorde MTU-en for vegen.
- `set_ttl` set IPv4-TTL eller talet på hopp for IPv6, medan `set_ecn` bytter ECN-merkinga for utgåande trafikk.

`TcpLink` tilbyr ein påliteleg straum med rammaformatet `[u16_be lengde | nyttelest]`, deklarerer `LinkCaps::RELIABLE_STREAM` og støttar rammefordeling og -mottak gjennom ein reservert hovud på 2 byte og nullkopierte `BytesMut`-buffrar. Han tilbyg òg `recv_frame_bytes_mut`, som kan skore ut kontrollerte `BytesMut`-rammer direkte. `connect` etablerer lenkja, medan `connect_reuse` og `sim_open_reuse` støttar samstundes opning av TCP. `TcpListener::bind` og `accept` tek imot samband. `TcpError` og `TcpResult` samlar feilinformasjonen.

### `HioMpConn` og `HioMpListener`

`HioMpConn` er eit handtak for ei enkelt sesjon. Den underliggjande reactor-en held fram med å køyre til sambandet blir stengt:

- `connect(link_li, peer_addr_li, cfg)`: klienten ringjer opp, og vegane blir etablerte i par som `(link, peer_addr)`.
- `listen(link_li, cfg)`: tenaren opprettar ein sesjon på ei allereie bunden lenkje.
- `from_punched(role, path_li, cfg)`: brukar ein `PunchedPath` som er oppretta gjennom portgjennomslag, og held den lokale og den eksterne sida i eitt-til-eitt-samsvar.
- `handle()`: hentar ein `&MpShardHandle` for arbeidarar på ulike kjernar.
- `local_addr_li()`: adressa som den underliggjande lenkja er bunden til.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: legg vegar til ei køyrande sesjon utan å stenge han.
- `path_delivered_li()` / `path_rx_byte_li()`: tel samanlagde acked- og RX-byte per veg.
- `telemetry()`: les telemetry utan å halde på handtaket.
- `into_handle()`: konsumerer handtaket og hentar ut `MpShardHandle` slik at det kan flyttast mellom trådar.

`HioMpListener::plan(addr, port_cnt, cfg)` registrerer berre bindingsplanen. `accept` binder portane inne i hio-køyremiljøet og returnerer ein serverbasert `HioMpConn<HioUdpLink>`. `plan_addr_li` kan gjenbruke ei spesifisert adresse.

### Felles sesjonshandtak `MpSessionHandle`

`HioMpConn` og `MuxSessionHandle` gjenbrukar begge `MpSessionHandle` gjennom `Deref`, slik at metodar for straumar, datapakkar, handhelsing og statistikk berre treng å implementerast éin gong:

- `open_stream` / `send` / `recv`: påliteleg straum.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: upålitelege datapakkar.
- `close`: stengjer sambandet på ein elegant måte.
- `wait_established` / `is_established`: Vent på eller kjem etter om handskakinga er fullført.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: Statistikk og øyeblikksbilete av ruter.
- `handle()`: Hent ein `MpShardHandle`.

### `MpShardHandle`

Ei avgrensa handtak mellom kjernuavhengige korutinar og reactor, med støtte for `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, sending og mottak av datapakkar og `close`. Ho hindrar at øktestatusen i `Rc<RefCell<_>>` blir teken med ut av reactor-tråden.

### `HioMpMux` og `MuxSessionHandle`

`HioMpMux` gjenbrukar ein delt UDP-port og ein TCP-lyttarport for forvirra økt-ID-ar:

- `new(udp_li, tcp_listener_li)`: Startar ein eintråda multipleksar.
- `register(key, cfg)`: Registrerer ei økt med `ObfsKey` og returnerer ein `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: Knyttar ein roaming- eller failback-transport til ei eksisterande økt.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: Spørringar i administrasjonsflata.
- `send_punch`: Sender ei forvirra NAT-tråkkingspakke frå den delte UDP-socketen.
- `dial_mux_tcp`: Ringjer til den delte TCP-lyttarporten hos motparten og fullfører autentiseringa.

`MuxSessionHandle` er handtaket for éi registrert økt i `HioMpMux`:

- `session_id()`: Hentar det registrerte øktnummeret.
- `path_cnt()`: Hentar talet på ruter som er registrerte gjennom multipleksaren.
- Resten av metodane for straumar, datapakkar, handskaking og statistikk gjenbrukar `MpSessionHandle` via `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` og `tcp_rx_cap` oppgjev tilrådde konfigurasjonar for tenaren.

### Vert for NAT-tråkking

`HioPunchHost` implementerer `PunchHost` frå [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) og tilbyr UDP-tilknyting, portpool, samla TCP-opning, søvn og klokke, slik at NAT-tråkkingsstrategiar kan køyre direkte på ekte socketar.

`ObfsPunchHost::new(key, dir_client)` legg dessutan eit lag med [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ovanpå, slik at alle NAT-tråkkingsstrategiar fungerer transparent over forvirra samband; `new_aead256` nyttar ein retningsbestemt AES-256-GCM-nøkkel.

### Relaterte crate

- [hio](https://atomgit.com/net3/hio): Asynkron køyremiljø og socketar baserte på completions på lågt nivå.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Tilstandsautomatar for fleirvegsprotokollar.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraksjonar og buffertraitar for samband.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): Forvirring og AEAD-innpakking.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Strategiar og samordning for NAT-tråkking.

## Detaljar for ytlingstesting

${ ./bench/detail.md }
