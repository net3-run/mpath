# Op hio gebaseerde multi-pad-oordragaanpaslaag

`mpath-hio` sluit die sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sessies aan by die [hio](https://atomgit.com/net3/hio) runtime.

n reaktor-taak hou die sessietoestand op; verskeiden stuur-ontvang-taake dryf die onderliggende skakels aan; oor-draad-oproeperkommunikasie met die reaktor word deur 'n beperkte snystuk-handvatsel gefasiliteer. Hierdie crate doen slegs aanpassing: nul-kopie-blaaie, UDP/TCP-draers, gedeelde poortmultiplieksering en gatboor-gastheer, sonder om hio se runtime en skedulering opnuut te implementeer.

## Prestasie-vergelyking

${ ./bench/overview.md }

## Gebruik en interfasie

```rust
//! Demontreer die opbou van 'n dubbel-skakel UDP multi-pad-sessie op die hio runtime en die oordrag van 'n stroom.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Die bediener bind twee UDP-skakels op poort 0; poorte word eers werklik beslag gelê na accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Die kliënt bind twee skakels op dieselfde adres en bou twee simmetriese paaie met die bediener se werklike adresse
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Maak 'n geordende hoëspoed-stroom oop; stuur en sluit dan onmiddellik die skryfrigting met FIN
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
    println!("{} bytes ontvang", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Die volledige kode is te vind in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` en `LocalSlabPool`

`SlabPage` is 'n hergebruikbare blaaie uit 'n draad-lokale arena; `SLAB_CAP` is 2 KiB. Dit implementeer `mpath_link::OwnedBuf` en gebruik 'n kop-kursor om gereserveerde spasie op te teken:

- `clear` / `copy_from` / `try_copy_from`: hergebruik dieselfde geheueblok om inhoud oor te skryf.
- `reserve_head` / `advance` / `unadvance`: plaas 'n kop op of verwyder 'n kop van die skakel in pleks, sonder om die belasting te verskuif.
- `prepare_for_rx` / `prepare_len`: berei die lengte en skryfbare interval voor vóór ontvangs.

`LocalSlabPool::new(prealloc)` preallokeer die arena; `take` neem die verstekbladsy; `take_for(cap)` neem die kleinste bladsy wat `cap` kan akkommodeer; `SlabPage` word by `Drop` onmiddellik aan die poel terugbesorg; `trim_idle_rss` gee fisiese bladsye aan die stelsel terug wanneer dit ledig is.

### UDP- en TCP-draers

`HioUdpLink` omsluit 'n gefineerde UDP-socket en implementeer `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: 'n enkele socket of 'n sekwenansiële poortpoel.
- `bind_reuse_port`: deel dieselfde poort oor veelkern-workers, met die kernel wat per stroom versprei.
- By konstruktie word GSO en Linux se `UDP_GRO` ondersoek; `with_mtu` oorskryf die gemeldde paa-MTU.
- `set_ttl` stel die IPv4-TTL of IPv6-hops; `set_ecn` skakel die uitgaande ECN-merke.

`TcpLink` bied 'n betroubare stroom met raamverdeling volgens `[u16_be lengte | lading]`, verklaar `LinkCaps::RELIABLE_STREAM` en ondersteun raamgebaseerde ontvangs en versending deur 'n 2-greep voorafgereserveerde kop en 'n zero-copy `BytesMut`-aanpassingsbuffer (bied ook `recv_frame_bytes_mut` om direk beheerbare `BytesMut`-rame uit te sny). `connect` vestig 'n skakel; `connect_reuse` en `sim_open_reuse` ondersteun gelyktydige TCP-oopening; `TcpListener::bind` en `accept` aanvaar verbindings. `TcpError` en `TcpResult` versamel foute.

### `HioMpConn` en `HioMpListener`

`HioMpConn` is 'n enkel-sessieverbindingshandvatsel; die onderliggende reaktor bly loop totdat dit toegemaak word:

- `connect(link_li, peer_addr_li, cfg)`: kliënt skakel op; paaie word in `(link, peer_addr)`-pare opgebou.
- `listen(link_li, cfg)`: die bediener bou 'n sessie op 'n reeds gebinde skakel.
- `from_punched(role, path_li, cfg)`: gebruik 'n `PunchedPath` direk wat deur gatboor verkry is, en behou 'n een-té-één-ooreenstemming tussen plaaslik en ver.
- `handle()`: verkry die `&MpShardHandle` van 'n oor-kern worker.
- `local_addr_li()`: die onderliggende skakel se gebinde adres.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: voeg paaie termies by 'n lopende sessie.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulatiewe acked / RX bytes per pad.
- `telemetry()`: 'n nie-houende telemetry-lees-handvatsel.
- `into_handle()`: verbruik die handvatsel en neem die `MpShardHandle` weg vir oor-draad-verbewing.

`HioMpListener::plan(addr, port_cnt, cfg)` registreer slegs 'n bind-plan; by `accept` word poorte binne die hio runtime gebind en 'n bediener `HioMpConn<HioUdpLink>` teruggegee; `plan_addr_li` hergebruik 'n opgespesifiseerde adres.

### Gedeelde sessie-handvatsel `MpSessionHandle`

`HioMpConn` en `MuxSessionHandle` hergebruik beide `MpSessionHandle` deur `Deref`; stroom-, datagram-, handdruk- en statistiekmetodes word slegs een keer geïmplementeer:

- `open_stream` / `send` / `recv`: betroubare stroom.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: onbetroubare datagramme.
- `close`: elegante sluiting.
- `wait_established` / `is_established`: wag vir of kontroleer of die handdruk voltooi is.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistiek en pad-skyfpie.
- `handle()`: verkry die `MpShardHandle`.

### `MpShardHandle`

n beperkte handvatsel tussen oor-kern korutines en die reaktor; ondersteun `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram-stuur/ontvang en `close`. Dit voorkom dat `Rc<RefCell<_>>`-sessietoestand uit die reaktor-draad gesleep word.

### `HioMpMux` en `MuxSessionHandle`

`HioMpMux` hergebruik 'n gedeelde UDP-poort en 'n TCP-luisterpoort per verskoning-sessie-ID:

- `new(udp_li, tcp_listener_li)`: begin 'n enkele-draad multipliekser.
- `register(key, cfg)`: registreer 'n sessie met `ObfsKey` en gee 'n `MuxSessionHandle` terug.
- `attach_udp_link` / `attach_tcp_link`: hegt 'n ronddraaiende of terugval-draer by 'n bestaande sessie.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: bestuursvlak-navrae.
- `send_punch`: stuur 'n verskoonde gatboor-soekpakket vanaf die gedeelde UDP-socket.
- `dial_mux_tcp`: skakel op na die ander party se gedeelde TCP-luisterpoort en voltooi outentikasie.

`MuxSessionHandle` is 'n geregistreerde enkel-sessie-handvatsel binne `HioMpMux`:

- `session_id()`: die geregistreerde sessienommer.
- `path_cnt()`: die huidige aantal paaie wat by die multipliekser geregistreer is.
- Oorige stroom-, datagram-, handdruk- en statistiekmetodes hergebruik `MpSessionHandle` deur `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` en `tcp_rx_cap` verskaf die aanbevole bedienerkonfigurasie.

### Gatboor-gastheer

`HioPunchHost` implementeer [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-se `PunchHost` en bied UDP-bind, poortpoel, TCP-geltimeerde opening, slaap en klok, sodat gatboor-strategieë direk op werklike sokkels kan loop.

`ObfsPunchHost::new(key, dir_client)` pak 'n ekstra laag [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) daaroor, sodat alle gatboor-strategieë op verskoonde skakels deursigtig werk; `new_aead256` gebruik 'n rigting-gebaseerde AES-256-GCM-sleutel.

### Verwante crate

- [hio](https://atomgit.com/net3/hio): onderliggende voltoei-gebaseerde asinkron runtime en sokkels.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): multi-pad-protokol-toestatemaskien.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): skakel-abstraksie en buffel-trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): verskoning en AEAD-omskepping.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): gatboor-strategieë en koördinasie.

## Prestasie-evaluasiedetail

${ ./bench/detail.md }
