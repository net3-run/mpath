# hio-n oinarritutako bide anitzeko transmisiorako egokitzapen-geruza

`mpath-hio`-k sans-I/O-ko [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) saioak [hio](https://atomgit.com/net3/hio) exekuzio-denborara konektatzen ditu.

Reactor-tantak saioaren egoera gordetzen du, eta hainbat bidaltze- eta jasotze-tantak beheko mailako loturak bultzatzen dituzte; hariz kanpoko deitzaileek reactorrekin komunikatzen dira mugatutako zatiketa-eskubideen bidez. Crate honek egokitzapena baino ez du egiten: kopiatu gabe orri-biltegia, UDP/TCP garraiatzaileak, portu partekatuko anplifikazioa eta zulo-zeharkatzerako ostalari-funtzioa; ez du hio-ren exekuzio-denborarik edo programaziorik berriz inplementatzen.

## Errendimendu-konparazioa

${ ./bench/overview.md }

## Erabilera eta interfazeak

```rust
//! Adibideak erakusten du nola ezarri UDP bide anitzeko saio bat, bi loturarekin, hio-ren exekuzio-denboran, eta fluxu bat transmititzeko.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Zerbitzariak bi UDP lotura lotzen ditu 0 portuan; portua benetan ez du hartzen accept-a egin arte.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Bezeroak bi lotura lotzen ditu helbide berean, eta bi bide simetrikoak sortzen ditu zerbitzariaren benetako helbidearekin.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Ireki fluxu ordenatu eta azkar bat; bidali ondoren, itxi idazketa-alderdia FIN batekin.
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
    println!("{} byte jaso dira", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kode osoa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) fitxategian dago.

### `SlabPage` eta `LocalSlabPool`

`SlabPage` hariz barruko arena bateko berrerabilgarriak diren orriak dira, eta `SLAB_CAP` 2 KiB-koa da. `mpath_link::OwnedBuf` inplementatzen du, eta buruko markagailu baten bidez gordetako espazioa erregistratzen du:

- `clear` / `copy_from` / `try_copy_from`: memoria-bloke bera berrerabiliz edukia beridazten du.
- `reserve_head` / `advance` / `unadvance`: loturan burua bertan gehitzen edo kentzen du, zama mugitu gabe.
- `prepare_for_rx` / `prepare_len`: jasotzeko prestaketa egiten du, luzera eta idazteko tartea antolatuz.

`LocalSlabPool::new(prealloc)`-k arena aurretik esleitzen du; `take`-k orri lehenetsia hartzen du, eta `take_for(cap)`-k `cap`-a onartzeko gai den orririk txikiena. `SlabPage`-k bere `Drop` inplementazioaren bidez berehala itzultzen du orria biltegira, eta `trim_idle_rss`-k sistema fisikoko orriak itzultzen ditu aktibo ez daudenean.

### UDP eta TCP garraiatzaileak

`HioUdpLink`-k UDP soket optimizatua bildu eta `AsyncLink<SlabPage>` inplementatzen du:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: soket bakarra edo portu-sorta sekuentziala.
- `bind_reuse_port`: portu bera partekatu ahal izateko nukleo anitzeko langileek; nukleoak fluxuaren arabera banatzen ditu paketeak.
- Konstruktorean GSO eta Linux-eko `UDP_GRO` detektatzen ditu; `with_mtu`-k iragarritako bideko MTU gainidazten du.
- `set_ttl`-k IPv4-ko TTL-a edo IPv6-ko jauki-kopurua ezartzen du, eta `set_ecn`-k irteteko ECN markak aldatzen ditu.

`TcpLink`-k `[u16_be luzera | zama]` markatutako markak dituen fluxu fidagarria eskaintzen du; `LinkCaps::RELIABLE_STREAM` adierazten du, eta 2 byteko buru gordetako espazioaren eta kopiatu gabe `BytesMut`-en bidez egokitutako buferren laguntzaz markak bidaltzeko eta jasotzeko aukera ematen du (halaber, `recv_frame_bytes_mut` eskaintzen du, kontrolatutako `BytesMut` markak zuzenean atera ahal izateko). `connect`-k lotura sortzen du; `connect_reuse` eta `sim_open_reuse`-k TCP loturak aldi berean irekitzea ahalbidetzen dute; `TcpListener::bind` eta `accept`-ek konexioak onartzen dituzte. `TcpError` eta `TcpResult`-ek akatsak biltzen dituzte.

### `HioMpConn` eta `HioMpListener`

`HioMpConn` saio bakarreko konexio-eskubidea da; beheko reactor-a itxi arte jarraitzen du martxan:

- `connect(link_li, peer_addr_li, cfg)`: bezeroaren deialdia; bideak `(link, peer_addr)` bikoteen arabera sortzen dira.
- `listen(link_li, cfg)`: zerbitzariak saio bat sortzen du dagoeneko lotutako lotura batean.
- `from_punched(role, path_li, cfg)`: zulo-zeharkatzearen bidez lortutako `PunchedPath` zuzenean erabiltzen du, tokiko eta urruneko bideen parekatzea mantenduz.
- `handle()`: nukleo anitzeko langileentzako `&MpShardHandle` eskuratzen du.
- `local_addr_li()`: beheko loturaren lotutako helbidea.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: bideak saio martxan dagoenari hot-add egiten dizkiote.
- `path_delivered_li()` / `path_rx_byte_li()`: bide bakoitzeko acked eta RX byteak metatzen dituzte.
- `telemetry()`: telemetrya edukitzen ez duen irakurketa-eskubidea.
- `into_handle()`: eskubidea kontsumitzen du, `MpShardHandle` hartuz hariz kanpo mugitzeko.

`HioMpListener::plan(addr, port_cnt, cfg)`-k lotze-plana bakarrik erregistratzen du; `accept`-ek, hio-ren exekuzio-denboran, portuak lotzen ditu eta zerbitzariko `HioMpConn<HioUdpLink>` itzultzen du; `plan_addr_li`-k helbide jakin bat berrerabil dezake.

### Saio-eskubide partekatua: `MpSessionHandle`

`HioMpConn` eta `MuxSessionHandle` biak `Deref` bidez `MpSessionHandle` berrerabiltzen dute; fluxu, datagrama, eskukada eta estatistika-metodoak behin bakarrik inplementatzen dira:

- `open_stream` / `send` / `recv`: fluxu fidagarria.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagrama ez-fidagarriak.
- `close`: itxi modu elegantean.
- `wait_established` / `is_established`：eskukada osatua egotea itxitea edo egiaztatea.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：estatistikak eta bidearen argazkia.
- `handle()`：`MpShardHandle` lortzea.

### `MpShardHandle`

Nukleo arteko korutina eta reactor arteko helduleku mugatua; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagrama bidalketa-jasotzea eta `close` onartzen ditu. `Rc<RefCell<_>>` saio-egoera reactor-aren hariatik kanpora eramatea saihesten du.

### `HioMpMux` eta `MuxSessionHandle`

`HioMpMux`-ek saioen ID nahasiak erabiliz UDP ataka partekatua eta TCP entzule-ataka bat berrerabiltzen ditu:

- `new(udp_li, tcp_listener_li)`：hari bakarreko multiplexatzailea abiaraztea.
- `register(key, cfg)`：`ObfsKey` bidez saioa erregistratzea, `MuxSessionHandle` itzultzen du.
- `attach_udp_link` / `attach_tcp_link`：roaming- edo atzeraegite-eramailea saio existente batera lotzea.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：kudeaketa-geruzako kontsultak.
- `send_punch`：UDP soket partekatutik zulo-zapalketarako nahastutako detekzio-paketea bidaltzea.
- `dial_mux_tcp`：urruneko TCP entzule-ataka partekatura deitu eta autentifikazioa osatzea.

`MuxSessionHandle` `HioMpMux` barruan erregistratutako saio bakarreko heldulekua da:

- `session_id()`：erregistratutako saioaren zenbakia.
- `path_cnt()`：multiplexatzailearen bidez erregistratutako uneko bideen kopurua.
- Geratuko fluxu-, datagrama-, eskukada- eta estatistika-metodoek `Deref` bidez `MpSessionHandle` baliatzen dute.

`mux_driver_cfg`, `mux_runtime_builder` eta `tcp_rx_cap` zerbitzariarentzako konfigurazio gomendatuak ematen dituzte.

### Zulo-zapalketaren ostalaria

`HioPunchHost`-ek [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ataleko `PunchHost` inplementatzen du; UDP lotura, ataka-poola, TCP lotura aldi berekoak, loaldia eta ordua eskaintzen ditu, zulo-zapalketako estrategiak soket benetan zuzenean exekuta daitezen.

`ObfsPunchHost::new(key, dir_client)`-ek [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) geruza bat gehitzen dio gainean, zulo-zapalketako estrategia guztiek lotura nahasietan gardentasunez jardun dezaten; `new_aead256`-k noranzko AES-256-GCM giltza erabiltzen du.

### Crate lotuak

- [hio](https://atomgit.com/net3/hio)：behe-mailako exekuzio-eremu asinkrono konpletoa eta soketak.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：bide anitzeko protokoloaren egoera-makina.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：lotura-abstrakzioa eta buferizazio-traita.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：nahasketa eta AEAD enkapsulazioa.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：zulo-zapalketako estrategiak eta koordinazioa.

## Errendimendu-ebaluazioaren xehetasunak

${ ./bench/detail.md }
