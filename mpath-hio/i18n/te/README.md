# hio ఆధారిత బహు-మార్గ తరలింపు అనుకూలన స్తరం

`mpath-hio` అనేది sans-I/O యొక్క [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) సెషన్‌లను [hio](https://atomgit.com/net3/hio) రన్‌టైమ్‌కు అనుసంధానిస్తుంది.

ఒక రియాక్టర్ టాస్క్ సెషన్ స్థితిని భరిస్తుంది, అనేక పంపి/పొంది టాస్క్‌లు అంతర్గత లింక్‌లను ప్రేరేపిస్తాయి, క్రాస్-థ్రెడ్ పిలిచేవారు పరిమిత షార్డ్ హ్యాండిల్స్ ద్వారా రియాక్టర్‌తో సమాకామిస్తారు. ఈ crate కేవలం అనుకూలన చేస్తుంది: జీరో-కాపీ పేజీ పూల్, UDP/TCP వాహకాలు, పంచుకొనే పోర్ట్ మల్టీప్లెక్సింగ్ మరియు పంచ్ హోస్ట్, hio రన్‌టైమ్ మరియు షెడ్యూలింగ్‌ను మరల అమలుచేయదు.

## పనితీరు తీరుపు

${ ./bench/overview.md }

## వినియోగం మరియు ఇంటర్‌ఫేస్

```rust
//! hio రన్‌టైమ్‌పై డుయల్-లింక్ UDP బహు-మార్గ సెషన్‌ను స్థాపించి ఒక స్ట్రీమ్‌ను తరలించడాన్ని ప్రదర్శిస్తుంది.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // సర్వర్ పోర్ట్ 0 వద్ద రెండు UDP లింక్‌లను బైండ్ చేస్తుంది, accept తర్వాతే నిజంగా పోర్ట్‌ను అనుబంధిస్తుంది
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // క్లయింట్ ఒకే చిరునామా వద్ద రెండు లింక్‌లను బైండ్ చేస్తుంది, సర్వర్ వాస్తవ చిరునామాతో సౌరత్‍ర రెండు మార్గాలను ఏర్పరుస్తుంది
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ఒక క్రమబద్ధమైన హై-స్పీడ్ స్ట్రీమ్‌ను తెరిచి, పంపిన వెంటనే FIN తో రైటింగ్ దిశను మూసివేస్తుంది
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
    println!("{} బైట్లు అందుకుంది", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

పూర్తి కోడ్‌ను [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) లో చూడండి.

### `SlabPage` మరియు `LocalSlabPool`

`SlabPage` అనేది థ్రెడ్-లోకల్ arena నుండి వచ్చే పునర్వినియోగ పేజీ, `SLAB_CAP` 2 KiB. ఇది `mpath_link::OwnedBuf` ని అమలుచేస్తుంది, మరియు హెడ్ కర్సర్‌తో రిజర్వ్డ్ స్థలాన్ని నమోదు చేస్తుంది:

- `clear` / `copy_from` / `try_copy_from`: ఒకే మెమరీని పునర్వినియోగించి కంటెంట్‌ను మరల రెడేస్తుంది.
- `reserve_head` / `advance` / `unadvance`: లింక్‌పై ఇన్-ప్లేస్ హెడ్ వేయడం/కొట్టడం, పేలోడ్‌ను బదిలీ చేయదు.
- `prepare_for_rx` / `prepare_len`: రిసీప్షన్ ముందు పొడవు మరియు రైటేబుల్ ఇంటర్వల్‌ను సరిచేస్తుంది.

`LocalSlabPool::new(prealloc)` arenaను ముందుగానే కేటాయిస్తుంది, `take` డిఫాల్ట్ పేజీని తీసుకుంటుంది, `take_for(cap)` `cap`కు సరిపోయే అతి చిన్న పేజీని తీసుకుంటుంది, `SlabPage` `Drop` అయిన వెంటనే పూల్కు తిరిగి ఇవ్వబడుతుంది, `trim_idle_rss` ఐడిల్ సమయంలో భౌతిక పేజీలను సిస్టమ్కు తిరిగి ఇస్తుంది。

### UDP మరియు TCP వాహకాలు

`HioUdpLink` అనేది ట్యూన్ చేసిన UDP సాకెట్‌ను ప్యాక్ చేస్తుంది, `AsyncLink<SlabPage>` ని అమలుచేస్తుంది:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ఒకే సాకెట్ లేదా సీక్వెన్షియల్ పోర్ట్ పూల్.
- `bind_reuse_port`: మల్టీ-కోర్ వర్కర్‌లకు ఒకే పోర్ట్‌ను పంచుకోవడానికి, కర్నెల్‌ను ఫ్లో-ప్రకారం డిస్‌పాచ్‌కు అప్పగిస్తుంది.
- కన్‌స్ట్రక్షన్ సమయంలో GSO మరియు Linux `UDP_GRO` ను గుర్తించుతుంది; `with_mtu` ప్రకటించిన పాత్ MTU ని అతివ్యవహరిస్తుంది.
- `set_ttl` IPv4 TTL లేదా IPv6 హాప్ కౌంట్‌ను సెట్ చేస్తుంది, `set_ecn` అవుట్‌గోయింగ్ ECN మార్కింగ్‌ను టోగిల్ చేస్తుంది.

`TcpLink` `[u16_be పొడవు | పేలోడ్]` ఆకారంలో ఫ్రేమింగ్ చేసిన విశ్వసనీయ స్ట్రీమ్ను అందిస్తుంది, `LinkCaps::RELIABLE_STREAM`ను డిక్లేర్ చేస్తుంది మరియు 2-బైట్ రిజర్వ్డ్ హెడర్ మరియు `hio::buf::ByteBufMut` ద్వారా జీరో-కాపీ ఫ్రేమ్డ్ సెండ్/రిసీవ్కు మద్దతు ఇస్తుంది (అదనంగా నియంత్రించదగిన `BytesMut` ఫ్రేమ్లను నేరుగా కత్తిరించేందుకు `recv_frame_bytes_mut`ను అందిస్తుంది). `connect` లింక్ను ఏర్పాటు చేస్తుంది, `connect_reuse` మరియు `sim_open_reuse` TCP ఏకకాల ఓపెన్కు మద్దతు ఇస్తాయి, `TcpListener::bind` మరియు `accept` కనెక్షన్లను స్వీకరిస్తాయి. `TcpError` మరియు `TcpResult` లోపాలను సమీకరిస్తాయి。

### `HioMpConn` మరియు `HioMpListener`

`HioMpConn` అనేది సైంగిల్-సెషన్ కనెక్షన్ హ్యాండిల్, అంతర్గత రియాక్టర్ మూసివేయవచ్చే వరకు కొనసాగుతుంది:

- `connect(link_li, peer_addr_li, cfg)`: క్లయింట్ డయాల్ చేస్తుంది, మార్గాలు `(link, peer_addr)` జంటగా ఏర్పడతాయి.
- `listen(link_li, cfg)`: సర్వర్ బైండ్ చేసిన లింక్‌పై సెషన్‌ను ఏర్పరుస్తుంది.
- `from_punched(role, path_li, cfg)`: పంచ్ ద్వారా లభించిన `PunchedPath` ను నేరుగా ఉపయోగిస్తుంది, లోకల్ మరియు రిమోట్‌ల మధ్య ఒక్క-కొక్క అనురూపీకరణను నిలబెడుతుంది.
- `handle()`: క్రాస్-కోర్ వర్కర్ యొక్క `&MpShardHandle` ని పొందుతుంది.
- `local_addr_li()`: అంతర్గత లింక్ బైండ్ చేసిన చిరునామా.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: రనিং సెషన్‌కు హోట్-అడ్డ్ మార్గాలు.
- `path_delivered_li()` / `path_rx_byte_li()`: మార్గం-వారీగా acked / RX బైట్లను సంజ్ఞాసిస్తుంది.
- `telemetry()`: నాన్-ఓనింగ్ టెలిమెట్రీ రీడ్ హ్యాండిల్.
- `into_handle()`: హ్యాండిల్‌ను వినియోగించుకుని, క్రాస్-థ్రెడ్ మూవ్ కోసం `MpShardHandle` ను తీసుకుంటుంది.

`HioMpListener::plan(addr, port_cnt, cfg)` కేవలం బైండింగ్ ప్రణాళికను నమోదు చేస్తుంది, `accept` సమయంలో hio రన్‌టైమ్‌లో పోర్ట్‌లను బైండ్ చేసి సర్వర్ `HioMpConn<HioUdpLink>` ను తిరిగి ఇస్తుంది; `plan_addr_li` నిర్దీపించిన చిరునామాను పునర్వినియోగించవచ్చు.

### పంచుకొనే సెషన్ హ్యాండిల్ `MpSessionHandle`

`HioMpConn` మరియు `MuxSessionHandle` రెండూ `Deref` ద్వారా `MpSessionHandle` ను పునర్వినియోగిస్తాయి, స్ట్రీమ్, డేటాగ్రామ్, హ్యాండ్‌షేక్ మరియు గణాంక పద్ధతులు ఒకసారి మాత్రమే అమలుచేయబడతాయి:

- `open_stream` / `send` / `recv`: విశ్వసనీయ స్ట్రీమ్.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: అవిశ్వసనీయ డేటాగ్రామ్.
- `close`: మెలిగిన మూసివేయి.
- `wait_established` / `is_established`: హ్యాండ్‌షేక్ పూర్తయినదాన్ని ఎదురుచూడవడం లేదా అడగవడం.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: గణాంకాలు మరియు పాత్ స్నాప్‌షాట్.
- `handle()`: `MpShardHandle` ను పొందుతుంది.

### `MpShardHandle`

క్రాస్-కోర్ కోరూటీన్‌ల మరియు రియాక్టర్ మధ్య పరిమిత హ్యాండిల్, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, డేటాగ్రామ్ పంపి/పొంది మరియు `close`‌కు మద్దతిస్తుంది. ఇది `Rc<RefCell<_>>` సెషన్ స్థితిని రియాక్టర్ థ్రెడ్‌కు బయటకు తీసుకెళ్లకుండా చేస్తుంది.

### `HioMpMux` మరియు `MuxSessionHandle`

`HioMpMux` మిశ్రమ సెషన్ ID ఆధారంగా పంచుకొనే UDP పోర్ట్ మరియు ఒక TCP లిస్టెనింగ్ పోర్ట్‌ను పునర్వినియోగిస్తుంది:

- `new(udp_li, tcp_listener_li)`: సింగిల్-థ్రెడ్ మల్టీప్లెక్సర్‌ను ప్రారంభిస్తుంది.
- `register(key, cfg)`: `ObfsKey` తో సెషన్‌ను నమోదు చేసి, `MuxSessionHandle` ను తిరిగి ఇస్తుంది.
- `attach_udp_link` / `attach_tcp_link`: రోమింగ్ లేదా ఫాల్‌బ్యాక్ వాహకాలను ఉన్న సెషన్‌కు అటాచ్ చేస్తుంది.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: మేనేజ్‌మెంట్ ప్లేన్ క్వెరీలు.
- `send_punch`: పంచుకొనే UDP సాకెట్‌నుండి మిశ్రమ పంచ్ ప్రోబ్ ప్యాకెట్‌లను పంపిస్తుంది.
- `dial_mux_tcp`: పీర్ పంచుకొనే TCP లిస్టెనింగ్ పోర్ట్‌కు డయాల్ చేసి ఆధారితీకరణను పూర్తి చేస్తుంది.

`MuxSessionHandle` అనేది `HioMpMux` లో నమోదు చేయబడిన సైంగిల్-సెషన్ హ్యాండిల్:

- `session_id()`: నమోదు చేయబడిన సెషన్ నంబర్.
- `path_cnt()`: మల్టీప్లెక్సర్ ద్వారా నమోదు చేయబడిన ప్రస్తుత మార్గ సంఖ్య.
- మిగిలిన స్ట్రీమ్, డేటాగ్రామ్, హ్యాండ్‌షేక్ మరియు గణాంక పద్ధతులు `Deref` ద్వారా `MpSessionHandle` ను పునర్వినియోగిస్తాయి.

`mux_driver_cfg`, `mux_runtime_builder` మరియు `tcp_rx_cap` సర్వర్ సిఫార్సులను అందిస్తాయి.

### పంచ్ హోస్ట్

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) యొక్క `PunchHost` ని అమలుచేస్తుంది, UDP బైండింగ్, పోర్ట్ పూల్, TCP సైమల్టేనియస్ ఓపెన్, స్లీప్ మరియు క్లాక్‌ను అందిస్తుంది, పంచ్ స్ట్రాటెజీలు నేరుగా నిజమైన సాకెట్‌లపై కదం అయ్యేలా చేస్తుంది.

`ObfsPunchHost::new(key, dir_client)` దీని పైన ఒక అదనపు [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) పొరను అంచుతుంది, అన్ని పంచ్ స్ట్రాటెజీలు మిశ్రమ లింక్‌పై పారదృశ్యంగా పనిచేయడానికి; `new_aead256` దిశాత్మక AES-256-GCM కీ‌ను ఉపయోగిస్తుంది.

### సంబంధిత crate

- [hio](https://atomgit.com/net3/hio): అంతర్గత కాంప్లిషన్-బేస్డ్ అసింక్ రన్‌టైమ్ మరియు సాకెట్.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): బహు-మార్గ ప్రోటోకాల్ స్థితి యంత్రం.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): లింక్ అభిస్థానం మరియు బఫర్ ట్రెట్.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): మిశ్రమీకరణ మరియు AEAD వ్రాప్.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): పంచ్ స్ట్రాటెజీలు మరియు కార్యనిర్వహణ.

## పనితీరు మూల్యాంకనం వివరాలు

${ ./bench/detail.md }
