# Tabaka la Mabadiliko ya Usafirishaji wa Njia Nyingi Inalotegemea hio

`mpath-hio` inaweka mkutano wa sans-I/O wa [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) kuunganishwa na runtime ya [hio](https://atomgit.com/net3/hio).

Kazi ya reactor inabeba hali ya mkutano, kazi kadhaa za I/O zinazua vifaa vya chini, na waokunza kati ya nyuzi wanawasiliana na reactor kupitia mshika wa kipande kilichopungwa. Crate hii hufanya mabadiliko tu: pooli ya kurasa bila nukuu, mabawa ya UDP/TCP, mchamavu wa port kiashiria na mwenyeji wa kupiga shina, haiiandae upya runtime na usanidi wa hio.

## Ulinganishaji wa Ufanisi

${ ./bench/overview.md }

## Matumizi na Kiolesura

```rust
//! Kuonyesha kuunda mkutano wa njia nyingi za mabawa-mbili ya UDP kwenye runtime ya hio na kusaisha mtiririko mmoja.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Mteja hujiunga na mabawa mawili ya UDP kwenye port 0, port huchukiliwa halisi baada ya accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Mteja hujiunga na mabawa mawili ya anwani ile ile, na kujenga njia mbili zinazolingana kwa mzunguko kwa anwani halisi ya mteja
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Kufungua mtiririko wa mfululuo wa kasi ya juu, kutuma na baadhi ya mara kufunga upande wa kuandika kwa FIN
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
    println!("Pokee byte {}", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kodi kamili iko katika [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` na `LocalSlabPool`

`SlabPage` ni kurasa inayoweza kutumika upya inayotoka arena ya nyuzi, `SLAB_CAP` ni 2 KiB. Inakamilisha `mpath_link::OwnedBuf`, na kutumia kielelezi cha kichwa kumbuka nafasi iliyohifadhiwa:

- `clear` / `copy_from` / `try_copy_from`: kutumia upya sehemu ile ile ya hifadhi kuelekeza mawazo.
- `reserve_head` / `advance` / `unadvance`: kuongeza kichwa kwenye kifaa bila kugeuza mizigo.
- `prepare_for_rx` / `prepare_len`: kudhibiti urefu na nafasi ya kuandika kabla ya kupokea.

`LocalSlabPool::new(prealloc)` hutenga arena mapema, `take` huchukua ukurasa chaguo-msingi, `take_for(cap)` huchukua ukurasa mdogo zaidi unaoweza kubeba `cap`, `SlabPage` hurejeshwa kwenye hifadhi mara moja `Drop` inapotokea, `trim_idle_rss` hurudisha kurasa halisi kwa mfumo wakati hakuna shughuli.

### Mabawa ya UDP na TCP

`HioUdpLink` inagandisha UDP socket iliyopunguzwa, inakamilisha `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socket moja au pooli ya port mfululuzi.
- `bind_reuse_port`: kuwa na port ile ile kwa wanafanyakazi wa kielektroniki nyingi, na kuachwa kwa kernel kugawanya kwa mtiririko.
- Kwakutengwa, inakamua GSO na `UDP_GRO` ya Linux; `with_mtu` inabadilisha MTU ya njia iliyotangaziwa.
- `set_ttl` kuweka TTL ya IPv4 au umbali wa IPv6, `set_ecn` kubadilisha alama ya ECN ya kutuma.

`TcpLink` hutoa mtiririko thabiti unaofungwa katika fremu za `[u16_be urefu | mizigo]`, inatangaza `LinkCaps::RELIABLE_STREAM` na kurekebisha kumbukumbu ili kuwezesha kutuma na kupokea fremu kwa kutumia kichwa cha baiti 2 kilichohifadhiwa pamoja na `BytesMut` ya usafirishaji sifuri (pia hutoa `recv_frame_bytes_mut` iliyo na uwezo wa kuchukua fremu za `BytesMut` zinazodhibitiwa moja kwa moja). `connect` huunda muunganisho, `connect_reuse` na `sim_open_reuse` huwezesha ufunguzi wa pamoja wa TCP, huku `TcpListener::bind` na `accept` zikikubali muunganisho. `TcpError` na `TcpResult` hujumuisha makosa.

### `HioMpConn` na `HioMpListener`

`HioMpConn` ni mshika wa uhusiano wa mkutano mmoja, reactor ya chini inaendelea hadi ifungwe:

- `connect(link_li, peer_addr_li, cfg)`: mteja anapiga, njia zinaundwa kwa jozi ya `(link, peer_addr)`.
- `listen(link_li, cfg)`: mteja inajenga mkutano kwenye kifaa kilichojiungwa.
- `from_punched(role, path_li, cfg)`: kutumia moja kwa moja `PunchedPath` iliyopigwa shina, kuwa na ulinganishi wa ndani na ya mbali kwa moja kwa moja.
- `handle()`: kucheza mshika wa `&MpShardHandle` wa kielektroniki nyingi.
- `local_addr_li()`: anwani ya kufunga vifaa vya chini.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: kuongeza njia kwa mkutano unaendelea bila kusimamisha.
- `path_delivered_li()` / `path_rx_byte_li()`: jumla ya acked / RX bytes kwa njia kila njia.
- `telemetry()`: mshika wa kusoma telemetry usiobebwa.
- `into_handle()`: kutumia mshika, kuchukua `MpShardHandle` kushikili kati ya nyuzi.

`HioMpListener::plan(addr, port_cnt, cfg)` huandika mpango wa kujifunga tu, wakati wa `accept` hujifunga port ndani ya runtime ya hio na kurudisha mteja `HioMpConn<HioUdpLink>`; `plan_addr_li` inaweza kutumia upya anwani iliyowekwa.

### Mshika wa Mkutano Kiashiria `MpSessionHandle`

`HioMpConn` na `MuxSessionHandle` wote wanatumia upya `MpSessionHandle` kupitia `Deref`, maelezo ya mtiririko, data, ngumu na takwimu yakamilishwa mara moja:

- `open_stream` / `send` / `recv`: mtiririko wenye uaminifu.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: data isiyoaminifu.
- `close`: kufunga kwa utulivu.
- `wait_established` / `is_established`: kusubiri au kuuliza ngumu imeishia.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: takwimu na picha ya njia.
- `handle()`: kucheza `MpShardHandle`.

### `MpShardHandle`

Mshika kilichopungwa kati ya kazi za kielektroniki nyingi na reactor, inakubali `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, data na `close`. Inapunguza kuleta hali ya mkutano ya `Rc<RefCell<_>>` nje ya nyuzi ya reactor.

### `HioMpMux` na `MuxSessionHandle`

`HioMpMux` hutumia upya port ya UDP kiashiria na port moja ya TCP ya kusikiliza kwa ID ya mkutano iliyouchanganyika:

- `new(udp_li, tcp_listener_li)`: kuzindua mchamavu wa nyuzi moja.
- `register(key, cfg)`: kujeleza mkutano kwa `ObfsKey`, kurudisha `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: kufunga mabawa ya kujirueya au ya kurudi kwenye mkutano uliopo.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: utaratibu.
- `send_punch`: kutuma uchanganuzi wa kupiga shina uliouchanganyika kutoka kwa UDP socket kiashiria.
- `dial_mux_tcp`: kupigia port ya TCP ya kusikiliza ya mwenendo kila upande na kukamilisha uthibitisho.

`MuxSessionHandle` ni mshika wa mkutano mmoja uliojelezwa ndani ya `HioMpMux`:

- `session_id()`: namba ya mkutano uliojelezwa.
- `path_cnt()`: idadi ya njia zilizojiandikishwa kupitia mchamavu.
- Maelezo mengine ya mtiririko, data, ngumu na takwimu yanatumia upya `MpSessionHandle` kupitia `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` na `tcp_rx_cap` kutoa mabuni ya mteja.

### Mwenyeji wa Kupiga Shina

`HioPunchHost` inakamilisha `PunchHost` ya [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), ikitoa kujifunga UDP, pooli ya port, kufungua TCP kwa pamoja, kutumbika na saa, ili mkakati wa kupiga shina uweze kufanya kazi moja kwa moja kwenye socket halisi.

`ObfsPunchHost::new(key, dir_client)` inaweka kitambaa cha [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) juu, kuweza mkakati wote wa kupiga shina kufanya kazi kwa uwazi kwenye mabawa yaliouchanganyika; `new_aead256` hutumia kiufungo cha AES-256-GCM chenye mwelekeo.

### Crate Zinazohusiana

- [hio](https://atomgit.com/net3/hio): runtime ya chini ya ushindi wa async na socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): mfumo wa hali ya protokoli ya njia nyingi.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): utaratibu wa vifaa na trait ya bufa.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): uchanganuzi na taa ya AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): mkakati wa kupiga shina na usanidi.

## Taarifa ya Ulinganishaji wa Ufanisi

${ ./bench/detail.md }
