# Sraithe oiriúnaithe iompraíochta ilchosúin atá bunaithe ar hio

`mpath-hio` nascann seisean sans-I/O de [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) le rithith [hio](https://atomgit.com/net3/hio).

Coinneoidh tasc aonair an reactair staid an tseisín; tiocairt níos mó tascanna seoláin/ghabháil na naisc foinseacha; léimistí tras-snáithe a chuardaíonn leis an reactair tríd an lámhán mionán sinsearach. Ní dhéanann an crate seo ach oiriúnú: pool leathanach copáil nialasach, iompróirí UDP/TCP, ilsholáthú port comhroinnte agus óstach bualada pollaí, gan rithith agus sceidealú hio a athchreathadh.

## Comparáid feabhasa

${ ./bench/overview.md }

## Úsáid agus comhéagsáil

```rust
//! Taispeánann sé cruthú seisean ilchosúin UDP dhá-naisc ar rithith hio agus sruth amháin a iompar.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Ceanglaíonn an seirbhéas dhá naisc UDP ar phort 0, agus ní ghlacfaidh sé port go dtí go nglacfar
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Ceanglaíonn an t-áirí dhá naisc ar an seoladh céanna, agus cruthaíonn sé dhá chosúil siméadracha leis na seoltaí áirithe an seirbhéise
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Opcnaíonn sruth ardluas urdaithe amháin, agus nuair a seoltar, déanaimid an treo scríobh a dhúnadh le FIN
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
    println!("Ghnóthaigh {} bairnéad", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Tá an chód iomlán le fáil i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` agus `LocalSlabPool`

Is é `SlabPage` leathanach atá á ré-úsáid ó árna áitiúil na snáithe, agus `SLAB_CAP` ná 2 KiB. Soláthraíonn sé `mpath_link::OwnedBuf` agus úsáideann sé curadóir ceann chun spás ar feidhm a thaifeadadh:

- `clear` / `copy_from` / `try_copy_from`: athscríobh ábhar ag ré-úsáid an bhloic gcuimhne chéanna.
- `reserve_head` / `advance` / `unadvance`: ceann a chur in ionad ar an nasc, ceann a bhaint, gan an t-ualach a iompú.
- `prepare_for_rx` / `prepare_len`: faigh an fhad agus an eatras scríofa slán roimh ghlacadh.

`LocalSlabPool::new(prealloc)` réamh-chorraíonn an t-áireann, faigheann `take` an leathanach réamhshocraithe, faigheann `take_for(cap)` an leathanach is lú a ghlacfaidh `cap`, agus ar `SlabPage` a scriosadh aisghailear láithreach leis an bpoll; cuireann `trim_idle_rss` na leathanaigh fhisiciúla ar ais chuig an gcóras nuair atá siad neamhúsáidte.

### Iompróirí UDP agus TCP

Cuimsíonn `HioUdpLink` socad UDP a chothú, agus soláthraíonn `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socad amháin nó pool port in ord.
- `bind_reuse_port`: roinn port amháin idir oibrithe ilghrua, agus lig don ghnéas córais é a dháileáil de réir srutha.
- Aithníonn sé GSO agus `UDP_GRO` Linux ag tógáil; forghabhann `with_mtu` an MTU cosúil a thugann an t-ábhar amach.
- `set_ttl` socraíonn IPv4 TTL nó IPv6 léim; `set_ecn` athraíonn marc ECN amach.

Soláthraíonn `TcpLink` sruth iontaofa a fhrámaíonn sonraí mar `[u16_be fad | luchtú]`, aighníonn `LinkCaps::RELIABLE_STREAM`, agus tacaíonn sé le seoladh agus glacadh frámaí trí cheann 2 bhait réamhshocraithe agus buafair oiriúnaithe gan chóipeáil le `BytesMut` (soláthraíonn sé freisin `recv_frame_bytes_mut` chun frámaí `BytesMut` rialaithe a ghearradh go díreach). Cruthaíonn `connect` an nasc, tacaíonn `connect_reuse` agus `sim_open_reuse` le TCP a oscailt ag an am céanna, agus glacann `TcpListener::bind` agus `accept` nascanna. Cruinníonn `TcpError` agus `TcpResult` earráidí.

### `HioMpConn` agus `HioMpListener`

Is lámhán nasc seisein aonair é `HioMpConn`, agus leanann an reactor bunaidh ar a rith go dtí go dtarla dúnadh:

- `connect(link_li, peer_addr_li, cfg)`: dials an t-áirí, agus cruthaítear cosúilí ina bpairí de réir `(link, peer_addr)`.
- `listen(link_li, cfg)`: cruthaíonn an seirbhéas seisean ar nasc ceangailte.
- `from_punched(role, path_li, cfg)`: úsáid `PunchedPath` bualaithe go díreach, agus coinníonn sé comhoiriú 1:1 idir áitiúil agus ciúin.
- `handle()`: faigh `&MpShardHandle` do oibreoir trasghrua.
- `local_addr_li()`: seoladh ceangailte an naisc bhunaidh.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: cosúil teasa a chur leis an seisean atá ag rith.
- `path_delivered_li()` / `path_rx_byte_li()`: bailiú bairnéid acked / RX in aghaidh an naisc.
- `telemetry()`: lámhán léite telemetry neamh-inbhraite.
- `into_handle()`: úsáid an lámháin, faigh `MpShardHandle` le bogadh tras-snáithe.

Ní dhéanann `HioMpListener::plan(addr, port_cnt, cfg)` ach plean ceangail a thaifeadadh; ag am `accept` cheanglaítear an port laistigh de rithith hio agus tabharthar `HioMpConn<HioUdpLink>` seirbhéise ar ais; is féidir le `plan_addr_li` seoladh ar leith a ré-úsáid.

### Lámhán seisein comhroinnte `MpSessionHandle`

Ré-úsáidtear `MpSessionHandle` trí `HioMpConn` agus `MuxSessionHandle` faoi `Deref`; níos mionúla modhanna sruth, datagram, lámhdhréimh agus staitisticí déanta amháin:

- `open_stream` / `send` / `recv`: sruth inbhuanaithe.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagramaí neamh-inbhuanaithe.
- `close`: dúnadh grádocha.
- `wait_established` / `is_established`: fan nó fiafraigh faoi chríoch an lámhdhréimh.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: staitisticí agus snáipse chosúil.
- `handle()`: faigh `MpShardHandle`.

### `MpShardHandle`

Lámhán teoranta idir comhtreón trasghrua agus an reactor, a thacaíonn le `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, sealú agus glacadh datagramaí agus `close`. Éalaíonn sé staid `Rc<RefCell<_>>` an tseisín a iompú amach as snáith an reactair.

### `HioMpMux` agus `MuxSessionHandle`

Ré-úsáideann `HioMpMux` port comhroinnte UDP agus port éisteacha TCP aonair de réir ID seisein measctha:

- `new(udp_li, tcp_listener_li)`: tosaigh ilsholáthóir aon-shnáithe amháin.
- `register(key, cfg)`: cláraigh seisean le `ObfsKey`, agus tabhair `MuxSessionHandle` ar ais.
- `attach_udp_link` / `attach_tcp_link`: nasc iompróir roghnaithe nó foláith le seisean atá ann cheana.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: cheist ar thaobh bainiste.
- `send_punch`: seol pacéid scrúdaithe bualada pollaí atá measctha ón socad UDP comhroinnte.
- `dial_mux_tcp`: dials port éisteacha TCP comhroinnte an pháirtí eile agus críochnaigh aitheantas.

Is lámhán seisein aonair cláraithe laistigh de `HioMpMux` é `MuxSessionHandle`:

- `session_id()`: uimhir an tseisín chláraithe.
- `path_cnt()`: líon cosúlacha an lae inniu ar claonad an ilsholáthóra.
- Ré-úsáidtear `MpSessionHandle` faoi `Deref` do na modhanna eile sruth, datagram, lámhdhréimh agus staitisticí.

Tugann `mux_driver_cfg`, `mux_runtime_builder` agus `tcp_rx_cap` socruithe mholta ar son an seirbhéise.

### Óstach bualada pollaí

Soláthraíonn `HioPunchHost` `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), a sholáthraíonn ceangal UDP, pool port, oscailt comhthráthach TCP, caismeacht agus uair, agus ligeann sé do pholaicí bualada pollaí a rith go díreach ar shocaí fíor.

Cubhraíonn `ObfsPunchHost::new(key, dir_client)` sraith eile [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) air, chun gach polaic bualada pollaí a oibriú go tréshoilleach ar naisc measctha; úsáideann `new_aead256` eochair AES-256-GCM threoraithe.

### Crate gaolmhar

- [hio](https://atomgit.com/net3/hio): rithith asionach críochnaithe bunaidh agus socaid.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): meicníd staid an phrótacail ilchosúin.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): comhgha nasc agus trait bhothais.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): meascthaireacht agus cuibhearsaíocht AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): polaicí bualada pollaí agus comhordú.

## Sonraí de réir a chéile feabhasa

${ ./bench/detail.md }
