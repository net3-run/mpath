# Capa d'adaptació de transferència multipatha basada en hio

`mpath-hio` connecta les sessions de [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sans-I/O amb l'entorn d'execució de [hio](https://atomgit.com/net3/hio).

Una tasca del reactor deté l'estat de la sessió i diverses tasques d'enviament i recepció impulsen els enllaços subjacents; els cridants entre fils comuniquen amb el reactor a través d'un manipule fragmentat acotat. Aquest crate només adapta: piscina de pàgines zero-còpia, portadors UDP/TCP, multiplexació de ports compartits i amfitrió de perforació, sense reimplementar l'entorn d'execució i la planificació de hio.

## Comparació de rendiment

${ ./bench/overview.md }

## Ús i interfície

```rust
//! Demostra com establir una sessió multipatha UDP de doble enllaç a l'entorn d'execució de hio i transmetre un flux.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // El servidor vincula dos enllaços UDP al port 0; només després de accept s'ocupa realment el port
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // El client vincula dos enllaços a la mateixa adreça i estableix dos camins simètrics amb l'adreça real del servidor
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Obre un flux ordenat d'alta velocitat, envia i tanca immediatament el sentit d'escriptura amb FIN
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
    println!("Rebu {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

El codi complet es troba a [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` i `LocalSlabPool`

`SlabPage` és una pàgina reutilitzable d'una arena local del fil; `SLAB_CAP` és de 2 KiB. Implementa `mpath_link::OwnedBuf` i registra l'espai reservat amb un cursor de capçalera:

- `clear` / `copy_from` / `try_copy_from`: reescriu el contingut reutilitzant el mateix bloc de memòria.
- `reserve_head` / `advance` / `unadvance`: afegeix i treu capçaleres in situ a l'enllaç, sense moure la càrrega.
- `prepare_for_rx` / `prepare_len`: prepara la longitud i l'interval escrivible abans de la recepció.

`LocalSlabPool::new(prealloc)` prealloca una arena, `take` obté la pàgina per defecte, `take_for(cap)` obté la pàgina més petita que pot contenir `cap`, `SlabPage` torna immediatament al pool en `Drop`, `trim_idle_rss` retorna les pàgines físiques al sistema quan està inactiu.

### Portadors UDP i TCP

`HioUdpLink` encapsula un socket UDP optimitzat i implementa `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socket únic o piscina de ports seqüencial.
- `bind_reuse_port`: comparteix el mateix port entre workers multinucle i delega al nucli la distribució per flux.
- En construir, detecta GSO i `UDP_GRO` de Linux; `with_mtu` anul·la el MTU de ruta anunciat.
- `set_ttl` estableix el TTL d'IPv4 o el nombre de salts d'IPv6; `set_ecn` commuta el marcador ECN de sortida.

`TcpLink` proporciona un flux fiable amb trames en format `[u16_be longitud | càrrega útil]`, declara `LinkCaps::RELIABLE_STREAM` i admet l'enviament i la recepció de trames mitjançant una capçalera reservada de 2 bytes i una memòria intermèdia adaptadora `BytesMut` sense còpies (també ofereix `recv_frame_bytes_mut` per extreure directament trames `BytesMut` gestionables). `connect` estableix l'enllaç, `connect_reuse` i `sim_open_reuse` admeten l'obertura simultània de TCP, i `TcpListener::bind` i `accept` accepten connexions. `TcpError` i `TcpResult` recullen els errors.

### `HioMpConn` i `HioMpListener`

`HioMpConn` és el manipule de connexió d'una única sessió; el reactor subjacent continua en execució fins que es tanca:

- `connect(link_li, peer_addr_li, cfg)`: el client connecta; els camins s'estableixen en parelles segons `(link, peer_addr)`.
- `listen(link_li, cfg)`: el servidor crea una sessió en l'enllaç ja vinculat.
- `from_punched(role, path_li, cfg)`: utilitza directament el `PunchedPath` obtingut per perforació, mantenint la correspondència un-a-un local-remot.
- `handle()`: obté `&MpShardHandle` del worker multinucle.
- `local_addr_li()`: adreça de vinculació de l'enllaç subjacent.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: afegeix camins en calent a una sessió en execució.
- `path_delivered_li()` / `path_rx_byte_li()`: acumulació per camí de bytes reconeguts (acked) / de recepció.
- `telemetry()`: manipule de lectura de telemetria sense retenció.
- `into_handle()`: consumeix el manipule i extraureix `MpShardHandle` per moure'l entre fils.

`HioMpListener::plan(addr, port_cnt, cfg)` només registra el pla de vinculació; en `accept` s'assignen els ports dins de l'entorn d'execució de hio i es retorna el `HioMpConn<HioUdpLink>` del servidor; `plan_addr_li` permet reutilitzar l'adreça indicada.

### Manipule de sessió compartit `MpSessionHandle`

`HioMpConn` i `MuxSessionHandle` reutilitzen `MpSessionHandle` mitjançant `Deref`; els mètodes de fluxos, datagrames, negociació d'establiment i estadístiques s'implementen un sol cop:

- `open_stream` / `send` / `recv`: fluxos fiables.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagrames no fiables.
- `close`: tancament elegant.
- `wait_established` / `is_established`: esperar o consultar el final de la negociació d'establiment.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: estadístiques i instantani de camí.
- `handle()`: obté `MpShardHandle`.

### `MpShardHandle`

Manipule acotat entre corutines multinucle i el reactor, amb suport per a `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, enviament i recepció de datagrames i `close`. Evita portar l'estat de sessió `Rc<RefCell<_>>` fora del fil del reactor.

### `HioMpMux` i `MuxSessionHandle`

`HioMpMux` reutilitza el port UDP compartit i un port TCP d'escolta segons el ID de sessió ofuscada:

- `new(udp_li, tcp_listener_li)`: inicia el multiplexador de fil únic.
- `register(key, cfg)`: registra la sessió amb `ObfsKey` i retorna `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: associa portadors de roaming o de retrocés a una sessió existent.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: consultes de la plaça de gestió.
- `send_punch`: envia paquets de perforació ofuscats des del socket UDP compartit.
- `dial_mux_tcp`: connecta al port TCP compartit d'escolta del remot i completa l'autenticació.

`MuxSessionHandle` és el manipule d'una única sessió registrat dins de `HioMpMux`:

- `session_id()`: número de sessió registrada.
- `path_cnt()`: nombre actual de camins registrats pel multiplexador.
- La resta de mètodes de fluxos, datagrames, negociació d'establiment i estadístiques es reutilitzen mitjançant `Deref` sobre `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` i `tcp_rx_cap` proporcionen la configuració recomanada del servidor.

### Amfitrió de perforació

`HioPunchHost` implementa `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) i proporciona vinculació UDP, piscina de ports, obertura simultània TCP, son i rellotge, de manera que les estratègies de perforació puguin executar-se directament sobre sockets reals.

`ObfsPunchHost::new(key, dir_client)` afegeix una capa extra de [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) per damunt, de manera que totes les estratègies de perforació funcionin transparentment en enllaços ofuscats; `new_aead256` utilitza una clau direccional AES-256-GCM.

### Crates relacionades

- [hio](https://atomgit.com/net3/hio): entorn d'execució asíncron completatiu de baix nivell i sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): màquina d'estats del protocol multipath.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstracció d'enllaç i traits de búfer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ofuscació i encapsulament AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): estratègies de perforació i coordinació.

## Detall de la avaluació de rendiment

${ ./bench/detail.md }
