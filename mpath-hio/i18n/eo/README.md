# Adaptiga tavolo por plurvoja transsendo surbaze de hio

`mpath-hio` ligas la sans-I/O-sesionojn de [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) al la funkciumo de [hio](https://atomgit.com/net3/hio).

Unu reaktora tasko tenas la sesian staton; pluraj sendaj kaj ricevaj taskoj pelu la subajn ligilojn; interĉejaj alvokantoj komunikas kun la reaktoro per limigitaj fragmentaj teniloj. Ĉi tiu crate nur adaptas: senkopia paĝa rezervujo, UDP/TCP-portiloj, kunhavata havena plurmultiplexado kaj port-tranĉada gastiganto, sen denove efektivigi la funkciumon kaj planadon de hio.

## Rendimento-komparo

${ ./bench/overview.md }

## Uzo kaj interfacoj

```rust
//! Ekzemplo pri starigo de du-ligila UDP-plurvoja sesio sur la funkciumo de hio kaj transsendo de unu fluo.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // La servilo ligas du UDP-ligilojn al haveno 0; ĝi vere okupas la havenon nur post accept.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // La kliento ligas du ligilojn al la sama adreso kaj starigas du simetriajn vojojn laŭ la reala adreso de la servilo.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Malfermu ordigitan altrapidan fluon; post sendado tuj fermitu la skribdirekton per FIN.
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
    println!("Ricevitis {} bajtoj", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

La kompleta kodo troviĝas en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` kaj `LocalSlabPool`

`SlabPage` estas reuzebla paĝo el ĉejlokala areno; `SLAB_CAP` estas 2 KiB. Ĝi efektivigas `mpath_link::OwnedBuf` kaj per kapita kurzoro registras la rezervitan spacon:

- `clear` / `copy_from` / `try_copy_from`: reskribas la enhavon per la sama memorbloko.
- `reserve_head` / `advance` / `unadvance`: aldonas aŭ forigas kapon surloke en la ligilo, sen movi la ŝarĝon.
- `prepare_for_rx` / `prepare_len`: ordigas la longon kaj la skriveblan intervalon antaŭ ricevado.

`LocalSlabPool::new(prealloc)` antaŭalokas arenon; `take` prenas la defaŭltan paĝon; `take_for(cap)` prenas la plej malgrandan paĝon, kiu povas enhavi `cap`; `SlabPage` tuj revenas al la rezervujo per `Drop`; `trim_idle_rss` redonas senokupajn fizikajn paĝojn al la sistemo.

### UDP- kaj TCP-portiloj

`HioUdpLink` envolvas agorditan UDP-socketon kaj efektivigas `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: unu socketo aŭ sekvencan havenan rezervujon.
- `bind_reuse_port`: kunhavigas la saman havenon inter plurkernaj laboristoj; la kerno distribuas laŭ fluoj.
- Dum konstruado ĝi detektas GSO kaj Linux `UDP_GRO`; `with_mtu` superverkas la anoncitan vojan MTU.
- `set_ttl` agordas la IPv4-TTL aŭ la IPv6-saltojn; `set_ecn` ŝanĝas la elirajn ECN-markojn.

`TcpLink` disponigas fidindan fluon per kadroj de formo `[u16_be longo | ŝarĝo]`; ĝi deklaras `LinkCaps::RELIABLE_STREAM` kaj, per 2-bajta rezervita kapo kaj senkopia `BytesMut`-adaptita bufro, subtenas kadran sendadon kaj ricevadon (estas ankaŭ `recv_frame_bytes_mut`, kiu rekte eltranĉas regateblan `BytesMut`-kadro). `connect` starigas ligilon; `connect_reuse` kaj `sim_open_reuse` subtenas samtempan TCP-malfermon; `TcpListener::bind` kaj `accept` akceptas konektojn. `TcpError` kaj `TcpResult` kolektas erarojn.

### `HioMpConn` kaj `HioMpListener`

`HioMpConn` estas konekta tenilo por unu sesio; la suba reaktoro plu funkcias ĝis la fermo:

- `connect(link_li, peer_addr_li, cfg)`: kliento faras eliran konekton; vojoj estas starigitaj paroj laŭ `(link, peer_addr)`.
- `listen(link_li, cfg)`: la servilo starigas sesion sur jam ligita ligilo.
- `from_punched(role, path_li, cfg)`: rekte uzas `PunchedPath` akiritan per port-tranĉado, konservante unu-al-unu korespondon inter la loka kaj la malproksima flanko.
- `handle()`: akiras `&MpShardHandle` por interkernaj laboristoj.
- `local_addr_li()`: la ligita adreso de la suba ligilo.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: varmaldonas vojojn al funkcianta sesio.
- `path_delivered_li()` / `path_rx_byte_li()`: akumulas la ACK-itajn kaj ricevitajn bajtojn po vojo.
- `telemetry()`: senposeda telemetria lega tenilo.
- `into_handle()`: konsumas la tenilon kaj prenas `MpShardHandle` por interĉejaj movoj.

`HioMpListener::plan(addr, port_cnt, cfg)` nur registras la ligplanon; `accept` ligas havenojn ene de la hio-funciumo kaj redonas servilan `HioMpConn<HioUdpLink>`; `plan_addr_li` eblas reuzi specifitan adreson.

### Kunhavata sesia tenilo `MpSessionHandle`

`HioMpConn` kaj `MuxSessionHandle` ambaŭ reuzas `MpSessionHandle` per `Deref`; la metodoj por fluoj, datagramoj, manŝakado kaj statistiko efikas nur unufoje:

- `open_stream` / `send` / `recv`: fidinda fluo.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nefidinda datagramo.
- `close`: elegante fermas.
- `wait_established` / `is_established`：Atendi aŭ kontroli la kompletigon de la manŝakado.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：Statistikoj kaj momentbildo de la vojo.
- `handle()`：Akiri `MpShardHandle`.

### `MpShardHandle`

Limigita tenilo inter inter-nukleaj koreoj kaj la reaktoro, kiu subtenas `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, sendon kaj ricevon de datumgramoj, kaj `close`. Ĝi evitas elporti la sesian staton `Rc<RefCell<_>>` ekster la reaktora fadeno.

### `HioMpMux` kaj `MuxSessionHandle`

`HioMpMux` reuzas komunan UDP-pordon kaj unu TCP-aŭskultan pordon laŭ la kaŝita sesia ID:

- `new(udp_li, tcp_listener_li)`：Lanĉi unufadenan plurmultipleksilon.
- `register(key, cfg)`：Registri sesion per `ObfsKey` kaj redoni `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`：Alŝalti vagantan aŭ faldilan transportilon al ekzistanta sesio.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：Kontrolloj de la administrada tavolo.
- `send_punch`：Sendi kaŝitan traboran sondpaketon el la komuna UDP-dukto.
- `dial_mux_tcp`：Voki la komunan TCP-aŭskultan pordon de la kontraŭflanko kaj kompletigi la aŭtentigon.

`MuxSessionHandle` estas tenilo de unu sesio registrita en `HioMpMux`:

- `session_id()`：La registrita sesia numero.
- `path_cnt()`：La nuna nombro de vojoj registritaj per la plurmultipleksilo.
- La ceteraj metodoj por fluoj, datumgramoj, manŝakado kaj statistikoj reuzas `MpSessionHandle` per `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` kaj `tcp_rx_cap` donas rekomenditajn agordojn por la servila flanko.

### Trabora gastiganto

`HioPunchHost` efektivigas `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) kaj provizas UDP-ligon, portaron, samtempan malfermon de TCP, dormadon kaj horloĝon, tiel ke traboraj strategioj povas rekte funkcii sur realaj duktoj.

`ObfsPunchHost::new(key, dir_client)` surĵetas sur ĝin ankaŭ tavolon de [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), por ke ĉiuj traboraj strategioj travideble funkciu sur kaŝitaj ligiloj; `new_aead256` uzas direktilan AES-256-GCM-ŝlosilon.

### Rilataj crate-oj

- [hio](https://atomgit.com/net3/hio)：Suba nivela kompletiga asinkrona funkciigmedio kaj duktoj.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Ŝtatumatino de la plurvoja protokolo.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Ligila abstrakto kaj bufera trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：Ofuzigo kaj AEAD-enpakaĵo.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Traboraj strategioj kaj kunordigo.

## Detaloj de rendimentaj testoj

${ ./bench/detail.md }
