# Aðlögunarlag fyrir fjölslóðaflutning byggt á hio

`mpath-hio` tengir sessir [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) úr sans-I/O við [hio](https://atomgit.com/net3/hio) keyrsluumhverfi.

Eitt reactor-verkefni heldur á sessastöðu, en nokkur sendi- og móttökurvinnuþræðir rekja neðri tengslalagana. Kallendur milli þráða samskiptast við reactor með takmörkuðum brotahandföngum. Þessi crate aðlagar aðeins: núllafritunar síðubústaður, UDP/TCP-berar, sameiginleg portmargföldun og portgöngvert; keyrslu- og áætlunarkerfi hio eru ekki endurútfærð.

## Afkastasamanburður

${ ./bench/overview.md }

## Notkun og viðmót

```rust
//! Sýnir hvernig tvíslóðar UDP-fjölslóðasessur er stofnaður á hio-keyrsluumhverfi og streymi sent.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Þjónninn bindur tvö UDP-tengsl við port 0; portið er ekki rætt fyrr en eftir accept.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Viðskiptavinurinn bindur tvö tengsl við sömu staðsetningu og stofnar tvær samhverfar slóðir að raunverulegri staðsetningu þjónsins.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Opnaðu raðað háhraðastreymi, sendu og lokaðu skrifstefnunni með FIN strax á eftir.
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
    println!("Fengið {} bítar", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Fullur kóði er í [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` og `LocalSlabPool`

`SlabPage` er endurnýjanleg síða úr þráðbundnum arena; `SLAB_CAP` er 2 KiB. Hún útfærir `mpath_link::OwnedBuf` og notar vísbendingu í hausnum til að skrá fyrirvarað pláss:

- `clear` / `copy_from` / `try_copy_from`: endurnýtja sama minnissvæði til að skrifa nýtt efni.
- `reserve_head` / `advance` / `unadvance`: bæta við eða fjarlægja haus á staðnum á tenglinum án þess að færa ábyrgðina.
- `prepare_for_rx` / `prepare_len`: undirbúa lengd og skrifanlegt bil fyrir móttöku.

`LocalSlabPool::new(prealloc)` fyrirframdeilir arena, `take` tekur sjálfgefna síðu, `take_for(cap)` tekur minnstu síðu sem rúmar `cap`. `SlabPage` er skiluð strættil bústaðarins við `Drop`, og `trim_idle_rss` skilar ónotuðum eðlisfræðilegum síðum til kerfisins við hvílu.

### UDP- og TCP-berar

`HioUdpLink` vefur aðlöguð UDP-socket og útfærir `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: eitt socket eða röð portbústaða.
- `bind_reuse_port`: deila sama porti með fleiri kjarna-vinnuþráðum; kjarninn dreifar samkvæmt streymi.
- Við smíðun er GSO og Linux `UDP_GRO` kannað; `with_mtu` yfirskrifar tilkynnda slóð-MTU.
- `set_ttl` stillir IPv4-TTL eða IPv6-hoppafjölda, `set_ecn` skiptir um ECN-merkingu fyrir útgang.

`TcpLink` býður áreiðanlegt streymi með ramma af gerðinni `[u16_be lengd | ábyrgð]`, lýsir `LinkCaps::RELIABLE_STREAM` og styður rammamótun með tveggja bíta fyrirvaraða haus og núllafritandi `BytesMut`-búferrum (auk þess býður `recv_frame_bytes_mut` beina útskurð á stýranlegum `BytesMut`-römmum). `connect` stofnar tengingu, `connect_reuse` og `sim_open_reuse` styðja samtímis opnun TCP, en `TcpListener::bind` og `accept` taka við tengingum. `TcpError` og `TcpResult` safna saman villum.

### `HioMpConn` og `HioMpListener`

`HioMpConn` er handföng á einum sessa; neðri reactor heldur áfram að keyra þar til lokað er:

- `connect(link_li, peer_addr_li, cfg)`: viðskiptavinurinn hringir; slóðir stofnaðar í pörum samkvæmt `(link, peer_addr)`.
- `listen(link_li, cfg)`: þjónninn stofnar sessi á fyrirfram bundnum tengli.
- `from_punched(role, path_li, cfg)`: notar `PunchedPath` úr portgöngum beint og heldur ein-til-einn samsvari milli staðbundins og fjarlægs.
- `handle()`: fær `&MpShardHandle` fyrir kjarna-vinnuþráð.
- `local_addr_li()`: staðsetning sem neðri tengillinn er bundinn við.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: bætir slóðum við virkum sessi án endurræsingar.
- `path_delivered_li()` / `path_rx_byte_li()`: safnar saman staðfestum / RX-bítum fyrir hverja slóð.
- `telemetry()`: mælikvarðahandföng án eignar.
- `into_handle()`: eyðir handfanginu og færir `MpShardHandle` til milli þráða.

`HioMpListener::plan(addr, port_cnt, cfg)` skráir aðeins bindiáætlun; `accept` bindur portin innan hio-keyrsluumhverfisins og skilar þjóns-`HioMpConn<HioUdpLink>`; `plan_addr_li` getur endurnýtað tiltekna staðsetningu.

### Sameiginlegt sessuhandföng `MpSessionHandle`

`HioMpConn` og `MuxSessionHandle` nota báðar `MpSessionHandle` með `Deref`, þannig að aðferðir fyrir streymi, skilaboð, samþykki og tölfræði þurfa aðeins að vera útfærðar einu sinni:

- `open_stream` / `send` / `recv`: áreiðanlegt streymi.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: óáreiðanleg skilaboð.
- `close`: skýr lokað á sessi.
- `wait_established` / `is_established`: Bíða eftir eða athuga hvort handabaráttin sé lokið.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: Tölfræði og leiðamynd.
- `handle()`: Fáa `MpShardHandle`.

### `MpShardHandle`

Takmarkað handföng milli millikjarna samvirkniþráða og reactor; styður `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, sendingu og móttöku skilaboða og `close`. Kemur í veg fyrir að `Rc<RefCell<_>>` sessastöða sé flutt út úr reactor-þráðinum.

### `HioMpMux` og `MuxSessionHandle`

`HioMpMux` endurnýtar sameiginlegan UDP-hlið og einn TCP-hlustunarhlið með rugluðum sessukennitölum:

- `new(udp_li, tcp_listener_li)`: Ræsa einþræða fjölmiðlunaraðila.
- `register(key, cfg)`: Skrá sessu með `ObfsKey` og skila `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: Tengja göngulæsis- eða afturgreiningartengil við núverandi sessu.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: Spurningar um stjórnunarsvið.
- `send_punch`: Senda ruglaðar holuopnunarprófunarpakka frá sameiginlegum UDP-socketa.
- `dial_mux_tcp`: Hringja í sameiginlegan TCP-hlustunarhlið mótaðila og ljúka auðkenningu.

`MuxSessionHandle` er handföng fyrir eina sessu sem skráð er inni í `HioMpMux`:

- `session_id()`: Kennitala skráðrar sessu.
- `path_cnt()`: Fjöldi núverandi leiða sem skráðar eru með fjölmiðlunaraðilanum.
- Aðrar aðferðir fyrir streymi, skilaboð, handabaráttu og tölfræði endurnýta `MpSessionHandle` með `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` og `tcp_rx_cap` gefa ráðlagða uppsetningu fyrir þjónustuhlið.

### Holuopnunarvertur

`HioPunchHost` útfærir `PunchHost` úr [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) og býður upp á UDP-tengingu, hliðasafn, samtímis TCP-opnun, svæfingu og klukku, svo holuopnunaráætlanir geti keyrt beint á raunverulegum socketum.

`ObfsPunchHost::new(key, dir_client)` pakkar [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ofan á þetta, svo allar holuopnunaráætlanir starfi gagnsæja á rugluðum tenglum; `new_aead256` notar stefnubundin AES-256-GCM lykla.

### Tengdar crate

- [hio](https://atomgit.com/net3/hio): Undirliggjandi samþætt ósamhliða keyrsluumhverfi og socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Fjölmargra leiða samskiptamaskína.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Tengilabúnaður og buffertækni.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): Ruglun og AEAD-pökkun.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Holuopnunaráætlanir og samstilling.

## Ítarleg afkastamæling

${ ./bench/detail.md }
