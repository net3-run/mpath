# Shtresa e përshtatjes së transmetimit me shumë shtigje bazuar në hio

`mpath-hio` lidh sesionet e sans-I/O të [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) me kohëzgjatjen [hio](https://atomgit.com/net3/hio).

Një detyrë reactor mbajnë gjendjen e sesionit, disa detyra dërgim-pranimi shtyjnë linket e poshtëme, thirrësit ndër-fije komunikojnë me reaktorin përmes drejtuesve me kufij të copave. Ky crate bën vetëm përshtatje: puqi faqesh pa kopjim, mbartës UDP/TCP, multiplexing i portave të përbashkëta dhe pritës i hapjeve, pa e riimplementuar kohëzgjatjen dhe shpërndarjen e hio.

## Krahasim i performancës

${ ./bench/overview.md }

## Përdorimi dhe ndërfaqja

```rust
//! Shpjegon ndërtimin e një sesioni me shumë shtigje UDP me dy linkë në kohëzgjatjen hio dhe transferimin e një rrjedhe.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Shërbësi lidh dy linkë UDP në port 0, porti zetet vetëm pas accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klienti lidh dy linkë në të njëjtën adresë dhe ndërtues dy shtigje simetrike me adresën reale të shërbësit
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Hap një rrjedhe të renduar shpejt, dërgon dhe më pas mbyll menjëherë drejtimin e shkruar me FIN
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
    println!("u morën {} bajta", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kodi i plotë shihet te [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` dhe `LocalSlabPool`

`SlabPage` është një faqe e ripërdorshme nga arena lokale e fyes, `SLAB_CAP` është 2 KiB. Ajo implementon `mpath_link::OwnedBuf` dhe përdor një kurorë koke për të regjistruar hapësirën e rezervuar:

- `clear` / `copy_from` / `try_copy_from`: ripërdor memorien e njëjtë për të rishkruar përmbajtjen.
- `reserve_head` / `advance` / `unadvance`: shton ose hiq kokë aty ku është në link, pa lëvizur barrën.
- `prepare_for_rx` / `prepare_len`: para pranimit, rregullon gjatësinë dhe intervalin e shkruarshëm.

`LocalSlabPool::new(prealloc)` pararezervon arenën, `take` merr faqen e parazgjedhur, `take_for(cap)` merr faqen minimale që mban `cap`, `SlabPage` kthehet menjëherë në puqi me `Drop`, `trim_idle_rss` i kthen faqet fizike sistemit kur është prishur.

### Mbartësit UDP dhe TCP

`HioUdpLink` mban një socket UDP të rregulluar, implementon `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: një socket ose një puqi portesh me rend.
- `bind_reuse_port`: ndan të njëjtin port për punëtorë shumë-bërës, i lë sistemit të shpërtojë sipas rrjedhave.
- Gjatë ndërtimit zbulohen GSO dhe Linux `UDP_GRO`; `with_mtu` mbulon MTU-n e shpallur të shtigjit.
- `set_ttl` vendos TTL-in IPv4 ose numrin e hop-eve IPv6, `set_ecn` ndërron shenjën ECN për dërgim.

`TcpLink` ofron një rrjedhe të besueshme me kornizë `[u16_be gjatësia | barrë]`, deklaron `LinkCaps::RELIABLE_STREAM` dhe përmes një koke të rezervuar 2 bajta dhe adaptimit me kopjim zero të `BytesMut` mbështet kornizë dërgim-pranimi (ofron edhe `recv_frame_bytes_mut` që pranon direkt një `BytesMut` të kontrolluar). `connect` ndërtues një link, `connect_reuse` dhe `sim_open_reuse` mbështesin hapje simultane TCP, `TcpListener::bind` dhe `accept` pranojnë lidhjet. `TcpError` dhe `TcpResult` përlidhin gabimet.

### `HioMpConn` dhe `HioMpListener`

`HioMpConn` është një drejtues lidhjeje i një sesioni, reaktorin e poshtëm vazhdon të punojë deri në mbyllje:

- `connect(link_li, peer_addr_li, cfg)`: klienti thirr, shtigjet ndërtohen në çifte si `(link, peer_addr)`.
- `listen(link_li, cfg)`: shërbësi ndërtues sesion në link të lidhur.
- `from_punched(role, path_li, cfg)`: përdor direkt `PunchedPath` nga hapjet, mban korrespondencë një-për-një lokale-me-të-largët.
- `handle()`: merr `&MpShardHandle` të punëtorit ndër-bërës.
- `local_addr_li()`: adresa e lidhur e linkut të poshtëm.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: shton shtigje në sesionin në punim.
- `path_delivered_li()` / `path_rx_byte_li()`: numëron acked / RX bajta për çdo shtigj.
- `telemetry()`: drejtues leximi i telemetrisë pa mbajnie.
- `into_handle()`: konsumon drejtuesin, merr `MpShardHandle` për lëvizje ndër-fije.

`HioMpListener::plan(addr, port_cnt, cfg)` vetëm regjistron planin e lidhjes, `accept` lidh portet në kohëzgjatjen hio dhe kthen `HioMpConn<HioUdpLink>` të shërbësit; `plan_addr_li` ripërdor adresë të caktuar.

### Drejtuesi i përbashkët i sesionit `MpSessionHandle`

`HioMpConn` dhe `MuxSessionHandle` të dy përdorin `Deref` për të ripërdorur `MpSessionHandle`, metodat e rrjedhave, datagramave, dorëzimit dhe statistikat implementohen vetëm një herë:

- `open_stream` / `send` / `recv`: rrjedhë e besueshme.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagrama të pabesueshme.
- `close`: mbyllje e mirë.
- `wait_established` / `is_established`: pret ose kontrollon përfundimin e dorëzimit.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistika dhe pamje e rrugës.
- `handle()`: merr `MpShardHandle`.

### `MpShardHandle`

Maneti i kufizuar midis korutinave ndër-bërthamë dhe reaktorit, mbështet `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, dërgimin dhe marrjen e datagramave dhe `close`. Ai shmang nxjerrjen e gjendjes së seancës `Rc<RefCell<_>>` jashtë rrymës së reaktorit.

### `HioMpMux` dhe `MuxSessionHandle`

`HioMpMux` ripërdor portat e përbashkëta UDP dhe një portë dëgjuese TCP sipas ID-ve të seancave të maskuara:

- `new(udp_li, tcp_listener_li)`: nis një multipleksues me një rrymë të vetme.
- `register(key, cfg)`: regjiston seancën me `ObfsKey` dhe kthen `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: lidhin transportuesin roaming ose fallback me një seancë ekzistuese.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: pyetje të faqes së menaxhimit.
- `send_punch`: dërgon nga socket-i i përbashkët UDP një paketë zbulimi për depërtim, të maskuar.
- `dial_mux_tcp`: bën thirrje drejt portës së përbashkët TCP të palës tjetër dhe përfundon autentifikimin.

`MuxSessionHandle` është maneti i një seance të vetme i regjistruar brenda `HioMpMux`:

- `session_id()`: numri i seancës së regjistruar.
- `path_cnt()`: numri aktual i rrugëve të regjistruara përmes multipleksuesit.
- Metodat e tjera për rrjedha, datagrama, dorëzim dhe statistika ripërdorin `MpSessionHandle` përmes `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` dhe `tcp_rx_cap` japin konfigurimet e rekomanduara për serverin.

### Hosti i depërtimit

`HioPunchHost` implementon `PunchHost` të [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), duke ofruar lidhje UDP, grup porte, hapje njëkohësisht TCP, fjetje dhe orë, në mënyrë që politikat e depërtimit të mund të ekzekutohen drejtpërdrejt mbi socket-e reale.

`ObfsPunchHost::new(key, dir_client)` shton sipër saj edhe një shtresë [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), duke bërë që të gjitha politikat e depërtimit të funksionojnë në mënyrë transparente mbi lidhjet e maskuara; `new_aead256` përdor çelës AES-256-GCM me drejtim.

### Crate-t përkatëse

- [hio](https://atomgit.com/net3/hio): runtime-asinkron me përfundim në nivel të ulët dhe socket-e.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): makina me gjendje e protokollit shumërrugor.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksionet e lidhjes dhe trait-et e tamponimit.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): maskim dhe paketim AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): politika dhe koordinim i depërtimit.

## Hollësitë e vlerësimit të performancës

${ ./bench/detail.md }
