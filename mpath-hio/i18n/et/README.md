# Paljeteede edastuse kohanemiskiht hio põhjal

`mpath-hio` ühendab sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sessiooni [hio](https://atomgit.com/net3/hio) ajurakendusega.

Reaktori ülesanne hoiab sessiooni olekut, mitmed edastus-vastuvõtmise ülesanded juhivad alamkihi kanaleid ja lõimelised kutseandjad suhtlevad reaktoriga piiratud lõiguhandletega. See crate teeb ainult kohanemise: nullikopeerimise lehekülgede pool, UDP/TCP kandjad, jagatud portaali mitmesuunaline juhtimine ja auklöögi lõks, ei kordata hio ajurakenduse ja ajastuse implementatsiooni.

## Jõudluse võrdlus

${ ./bench/overview.md }

## Kasutamine ja liidesed

```rust
//! Näitab, kuidas hio ajurakenduses luua kahekanalise UDP paljeteede sessioon ja edastada üks voog.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server seob portaali 0 kaks UDP kanali, port hõivatakse alles accept järel
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klient seob samale aadressile kaks kanali ja loob sümmeetrilised kaks teed serveri tegelike aadressidega
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Avatakse korrapärane kiire voog, saadetakse ja kohe pärast suletakse kirje suund FIN-iga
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
    println!("Vastu võetud {} baiti", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Täielik kood: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` ja `LocalSlabPool`

`SlabPage` on kordkasutatav lehekülg lõimelokaalses arenas, `SLAB_CAP` on 2 KiB. See realiseerib `mpath_link::OwnedBuf` ja kasutab pea-kursorit reserveeritud ruumi registreerimiseks:

- `clear` / `copy_from` / `try_copy_from`: sama mälupiirkonna sisu ümberkirjutamine.
- `reserve_head` / `advance` / `unadvance`: pea lisamine ja eemaldamine kohapeal kanalis, koormus niisamagi.
- `prepare_for_rx` / `prepare_len`: pikkuse ja kirjutatava vahemiku korrastamine enne vastuvõttu.

`LocalSlabPool::new(prealloc)` eelvarustab arena, `take` võtab vaike lehekülje, `take_for(cap)` võtab väikeseima lehekülje, mis mahutab `cap`, `SlabPage` tagastatakse poolile kohe `Drop`-il, `trim_idle_rss` tagastab füüsilised leheküljed süsteemile vaba aja korral.

### UDP- ja TCP-kandjad

`HioUdpLink` ümbritseb optimeeritud UDP soketi ja realiseerib `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: üksik sokett või järjestikune portaali pool.
- `bind_reuse_port`: paljusüdameliste töötajate jaoks sama portaali jagamine, tuum jagab voogude kaupa.
- Loomisel tuvastatakse GSO ja Linuxi `UDP_GRO`; `with_mtu` katkeb teatanud tee MTU.
- `set_ttl` seadistab IPv4 TTL-i või IPv6 hüppede arvu, `set_ecn` lülitab väljumise ECN märki.

`TcpLink` pakub `[u16_be pikkus | koormus]` raamistusega usaldusväärset voogu, deklareerib `LinkCaps::RELIABLE_STREAM` ja toetab raamistuse saatmist-vastuvõttu 2-baity reserveeritud pea ja nullikopeerimise `BytesMut` baaspadjaga (lisaks on olemas `recv_frame_bytes_mut`, mis lõikab otse juhitava `BytesMut` raami). `connect` loob kanali, `connect_reuse` ja `sim_open_reuse` toetavad TCP samaaegset avamist, `TcpListener::bind` ja `accept` aktsepteerivad ühenduse. `TcpError` ja `TcpResult` koguvad vigu.

### `HioMpConn` ja `HioMpListener`

`HioMpConn` on ühe sessiooni ühenduse hannel, alamkihi reaktor töötab edasi kuni sulgemiseni:

- `connect(link_li, peer_addr_li, cfg)`: kliendi helendamine, teed loetakse paaride kaupa `(link, peer_addr)` alusel.
- `listen(link_li, cfg)`: server loob sessiooni juba seotud kanali.
- `from_punched(role, path_li, cfg)`: kasutab otse auuga saadud `PunchedPath`, hoiab kohaliku ja kaug ühe-ühe vastavuse.
- `handle()`: hankib tuumadevahelise töötaja `&MpShardHandle`.
- `local_addr_li()`: alamkihi kanali seotud aadress.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: käivas sessiooni teede sooj lisamine.
- `path_delivered_li()` / `path_rx_byte_li()`: tee kaupa kogutud acked / RX baiti.
- `telemetry()`: omamata telemetry lugemishannel.
- `into_handle()`: käsitab hanneli, võtab `MpShardHandle` lõimede vahel liigutamiseks.

`HioMpListener::plan(addr, port_cnt, cfg)` registreerib ainult seotava plaani, `accept`-il seotakse port hio ajurakenduses ja tagastatakse serveri `HioMpConn<HioUdpLink>`; `plan_addr_li` võimaldab määratud aadressi taaskasutada.

### Jagatud sessiooni hannel `MpSessionHandle`

`HioMpConn` ja `MuxSessionHandle` mõlemad taaskasutavad `MpSessionHandle`-i `Deref` kaudu, voogude, andmedgrammide, käepigistuse ja statistika meetodid realiseeritakse ainult üks kord:

- `open_stream` / `send` / `recv`: usaldusväärne voog.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: usaldamatud andmedgrammid.
- `close`: graatsiline sulgemine.
- `wait_established` / `is_established`: Ootab käepressi lõpetamist või pärib selle olekut.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: Statistika ja teede hetktõmmised.
- `handle()`: Hankib `MpShardHandle`.

### `MpShardHandle`

Tuumavaheline piiratud käepide korutiinide ja reactori vahel, mis toetab `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, andmelehtede saatmist ja vastuvõtmist ning `close`. See väldib `Rc<RefCell<_>>` seansi oleku väljaviimist reactori lõpust.

### `HioMpMux` ja `MuxSessionHandle`

`HioMpMux` jagab segumise seansi ID-de alusel ühist UDP-porti ja ühe TCP-kuulamisporta:

- `new(udp_li, tcp_listener_li)`: Käivitab ühelõngelise multiplekseri.
- `register(key, cfg)`: Registreerib seansi `ObfsKey` abil ja tagastab `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: Ühendab ränd- või tagasivõrgu kandja olemasoleva seansiga.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: Halduspoole päringud.
- `send_punch`: Saadab ühisest UDP-soketist segatud läbipõrkeuuringupaki.
- `dial_mux_tcp`: Ühendab vastaspoole ühisest TCP-kuulamisportini ja viib autentimise lõpule.

`MuxSessionHandle` on `HioMpMux`-is registreeritud ühe seansi käepide:

- `session_id()`: Registreeritud seansi number.
- `path_cnt()`: Multiplekseris registreeritud praeguste teede arv.
- Ülejäänud voogude, andmelehtede, käepressi ja statistika meetodid kasutavad `Deref` kaudu `MpSessionHandle`-i.

`mux_driver_cfg`, `mux_runtime_builder` ja `tcp_rx_cap` pakuvad serveri soovituslikku konfiguratsiooni.

### Läbipõrke host

`HioPunchHost` rakendab [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost`-i ning pakub UDP-sidumist, portide bassein, TCP samaaegset avamist, magamist ja kella, et läbipõrkestrateegiaid saaks otse reaalsete soketite peal käitada.

`ObfsPunchHost::new(key, dir_client)` lisab sellele veel [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) kihi, et kõik läbipõrkestrateegiad toimiksid läbipaistvalt segumisel ühendusel; `new_aead256` kasutab suunatud AES-256-GCM-võtit.

### Seotud crate'id

- [hio](https://atomgit.com/net3/hio): Algtaseme lõpuleviidav asünkroonne tööaeg ja soketid.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Mitmerajalise protokolli olekumasin.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Liideseta abstraktsioon ja puhvrite trait'id.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): Segamine ja AEAD-pakendamine.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Läbipõrkestrateegiad ja koordineerimine.

## Tootlikkuse hindamise üksikasjad

${ ./bench/detail.md }
