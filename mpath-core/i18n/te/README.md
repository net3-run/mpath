# బహు-మార్గ విశ్వసనీయ ప్రసరణ ప్రమాణం

`MpSession` అనేది I/O లేని బహు-మార్గ విశ్వసనీయ ప్రసరణ స్థితి యంత్రం: పిలువేది స్వీకరించిన డేటాగ్రామ్‌లు మరియు `Instant` ని ఇస్తే, పంపాల్సిన డేటాగ్రామ్‌లు తీస్తుంది. హ్యాండ్‌షేక్, ప్రతి మార్గం విడిగా ప్యాక్‌ెట్ నంబర్ స్థానం, అంతర్-మార్గం ఎంపిక-మళ్లీ ప్రసరణ, ప్రవాహం ప్రణాళిక మరియు ఆవకాశ నియంత్రణ అన్నీ స్థితి యంత్రంలో పూర్తి అవుతాయి.

అదే సెషన్‌లో ప్రవాహం ఆధారంగా `Control` / `Highspeed` / `Smooth` పంపిణీ ఛానల్‌ను ఎంచుకోవచ్చు, ప్రతి మార్గం హై-స్పీడ్ మరియు స్మూత్ రెండు ఆవకాశ నియంత్రణ ఛానల్‌లు నిర్వహిస్తుంది; మార్గం జోడించవచ్చు, రిటైర్ చేయవచ్చు, సథానంలో చేతులలో తీసుకోవచ్చు మరియు మళ్లీ బైన్‌ చేయవచ్చు, బహు-నెట్‌కార్డ్, రోమింగ్ మరియు ఫెయిల్‌ఓవర్ కోసం.

కేంద్రం అసింక్ రన్‌టైమ్‌పై ఆధారపడదు. వైర్ ఫార్మాట్ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ను పునర్‌వినియోగం చేస్తుంది, ఆవకాశ అల్గారిథం [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ను పునర్‌వినియోగం చేస్తుంది, అసింక్ డ్రైవర్ కోసం [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) మరియు [hio](https://atomgit.com/net3/hio) చూడండి.

## పనితీరు

${ ./bench/overview.md }

## వినియోగం మరియు ఇంటర్‌ఫేస్

```rust
//! మెమోరీ లూప్‌బ్యాక్ క్యూపై రెండు రన్నైమ్-ఫ్రీ `MpSession` పీర్‌లను ఏర్పాటు చేసి, డేటా మార్పిడి చేయడం ప్రదర్శిస్తుంది.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ఈ రౌండ్‌లో పంపాల్సిన డేటాగ్రామ్‌లు తీసి, ప్యాక్‌ెట్-బై-పాక్‌ెట్ పీర్‌కు అందించండి
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // సర్వర్ లోకల్ పోర్ట్‌ను ముందే సెట్ చేయడం, క్లయింట్ సక్రియంగా సర్వర్ మార్గం జోడిస్తుంది
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // రెండు తరఫులు Active లోకి వెళ్లేవరకు హ్యాండ్‌షేక్ చేయండి
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // హై-స్పీడ్ ఆర్డర్డ్ ప్రవాహం తెరిచి, రాయించి ముగించండి
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // పీర్ రీఅసెంబ్లీని డ్రైవ్ చేసి, పూర్తి చంక్ తీసుకోండి
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` సెషన్ సృష్టిస్తుంది; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` కనెక్షన్ స్థితిని అడిగేవి.

డేటా ఇన్‌పుట్ `on_datagram(path_id, &[u8], now)` మరియు జీరో-కాపీ `on_datagram_bytes(path_id, Bytes, now)`; రిటర్న్ వేలు ఖర్చుైన బైట్ల సంఖ్య. డేటా అవుట్‌పుట్ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, లేదా `TxSink` యొక్క `poll_transmit_into` ద్వారా పిలువేది బఫర్ పూల్‌లో సథానంలో రాయు. `next_timer(now)` తదుపరి డ్రైవ్ చేయాల్సిన సమయాన్ని తిరిగి ఇస్తుంది.

ప్రవాహం ఇంటర్‌ఫేస్: `open_stream(class, ordered)` ప్రవాహం సృష్టిస్తుంది, `queue_send` / `queue_send_or_return` రాయు, `finish_stream` పంపిణీ ముగిస్తుంది, `poll_chunk` `Chunk { stream, data, fin }` తీస్తుంది, `set_stream_class` సక్రియ ప్రవాహాన్ని సథానంలో ఛానల్ మార్చవచ్చు.

సెషన్-స్థాయి విశ్వాసాన భావి డేటాగ్రామ్‌లను `max_datagram_payload`, `queue_datagram` మరియు `poll_datagram` హ్యాండుల్ చేస్తాయి.

### మార్గం నిర్వహణ

`add_path` / `add_path_with_caps` / `add_path_with_meta` మార్గం జోడించి మార్గం నంబర్‌ను తిరిగి ఇస్తుంది. `add_path_with_meta` అడ్రెస్ ఫ్యామిలీ ఆధారంగా ప్రారంభ MTU మరియు ప్రోబ్ పరిమితిని ఎంచుకుంటుంది: IPv4 1340 బైట్ల నుండి, పరిమితి 1472, IPv6 1200 బైట్ల నుండి, పరిమితి 1452, జంబో ఫ్రేమ్ హింట్ 8972 వరకు. `MAY_FRAGMENT` ఉన్నప్పుడు పైకి ప్రోబ్‌ను దాటవేస్తుంది; ఫ్రాగ్‌మెంటేషన్ మద్దతు లేనప్పుడు `on_path_emsgsize` జీరో RTT తో పైపరిమితిని తగ్గిస్తుంది, తరువాత బేస్ మరియు ఇయర్లీ-స్టాప్ స్టెప్‌తో పైకి ప్రోబ్ చేస్తుంది. చిన్న ప్యాక్‌ెట్లు సాధారణంగా వచ్చినప్పుడు పెద్ద ప్యాక్‌ెట్లు నిరంతరం కోల్పోతే బ్లాక్‌హోల్ గా గుర్తించి, 1200 కి తగ్గించి 3, 8, 15, 30 సెకన్లు బ్యాక్‌ఓఫ్‌తో మళ్లీ ప్రోబ్ చేస్తుంది.

- `add_path_at` కొత్త లింక్‌తో రిటైర్డ్ స్లాట్‌ను సథానంలో చేస్తుంది, లైన్ ప్యాక్‌ెట్ నంబర్ స్థితిని నిలుపుతుంది.
- `retire_path` / `retire_stale_path` నిర్దిష్టం లేదా చాలా కాలంగా ప్రతిస్పందించని మార్గంలను రిటైర్ చేస్తుంది, `free_path_slot_cnt` రీసైక్లబుల్ స్లాట్లను అడిగేది.
- `rebind_path` అడ్రెస్ మారిన తర్వాత పీర్‌ను మళ్లీ బైన్‌ చేస్తుంది, `find_rebind_path` రీబైన్ చేయదగిన మార్గం కనుగొంటుంది.
- `on_path_lost` మార్గం కోల్పోయినట్లు గుర్తించు, `drain_path` ఇన్-ట్రాన్సిట్ ప్యాక్‌ెట్లు ఖాళీ అయిన తర్వాత మూసివేస్తుంది.
- `register_peer_addr` / `is_known_peer` సవీకార్య పీర్ అడ్రెస్‌లను నిర్వహిస్తుంది, `observed_addr` / `announce_observed_addr` NAT పరిశీలించిన అడ్రెస్‌లను హ్యాండుల్ చేస్తుంది.

### ప్రవాహం, ఆవకాశ మరియు డేటాగ్రామ్‌లు

`StreamClass` `Control` (సిగ్నలింగ్ మరియు క్యాటలాగ్), `Highspeed` (ఫార్గ్రౌండ్ బ్యాచ్) మరియు `Smooth` (బ్యాక్‌గ్రౌండ్ మరియు లో-లేటెన్సి) గా విభజించబడింది; షెడ్యూలింగ్ క్రమం `Control > Highspeed > Smooth`, `Smooth` అంటీ-స్టార్వేషన్ దిగువ పరిమితిని నిలుపుతుంది. `set_congestion_mode(mode, now)` అన్ని అవిశ్వసనీయ మార్గంలలో `mpath-cc` మోడ్‌ను మారుస్తుంది.

`PathState` `Probe`, `Active`, `Standby`, `Draining`, `Closed` గా ఉంటుంది, `is_live` తరలింపును ఇంకా కేరిగించవచ్చో లేదో నిర్ణయిస్తుంది. `CloseReason` సాధారణ మూసివేత, టైమ్‌అవుట్, బిజీ, ప్రోటోకాల్ టార్, నిరాకరణ, వెర్షన్ మిస్‌మ్యాచ్ మరియు సెషన్ మిస్‌మ్యాచ్‌లను విడదీస్తుంది.

### పరిశీలన

`stats()` `SessionStats` తిరిగి ఇస్తుంది, ఇందులో స్థితి, సెషన్ నంబర్, మార్గం సంఖ్య, సక్రియ మార్గం సంఖ్య, విండో మరియు ఇన్-ఫ్లయిట్ బైట్లు, డెలివరీ రేటు మరియు పెసింగ్ రేటు, కనిష్ట `srtt`, గరిష్టు క్యూ డెలె, హెచ్చైన లాస్ రేటు, రీట్రాన్స్‌మిటెడ్ ప్యాక్‌ెట్ల సంఖ్య, రీసీవ్ బఫర్ మరియు సెండ్ క్యూ ఉంటాయి.

`path_stat_into(&mut Vec<PathStat>)` ప్రతి-మార్గం స్నాప్‌షాట్‌ను నింపుతుంది, ఫీల్డ్‌లలో `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` ఉన్నాయి. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ప్రతి ఫీల్డ్‌కు డిగ్గి అడిగేవి.

### వైర్ ఫార్మాట్ మరియు FEC

`wire` మోడ్యూల్ 11-బైట్ ప్యాక్‌ెట్ హెడర్, కాంపోజబుల్ ఫ్రేమ్‌లు, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` మరియు `PacketKind` వంటి టైప్‌లను ఎక్స్‌పోర్ట్ చేస్తుంది, సెషన్‌ను ఉపయోగించకుండా ప్యాక్‌ెట్లను నిర్మించవచ్చు లేదా పరీక్షించవచ్చు.

`fec` మోడ్యూల్ `FecEncoder`, `FecDecoder` మరియు `FecParityFrame` ను ఎక్స్‌పోర్ట్ చేస్తుంది, సెషన్‌ బాహ్యంగా గ్రూప్ ఫార్వర్డ్ ఎర్రర్ కరెక్షన్‌ను అందిస్తుంది; `MpConfig` యొక్క `fec_group_len` మరియు `fec_parity_cnt` సెషన్‌ లోపల డిఫాల్ట్ నిష్పత్తిని నియంత్రిస్తాయి.

### కాన్ఫిగరేషన్

| ఫీల్డ్                             | డిఫాల్ట్ విలువ | అర్థం                                        |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | ప్రారంభ మరియు గరిష్టు MTU                    |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | సెషన్ విండో                                  |
| `path_max`                         | 32             | మార్గం పరిమితి                               |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | డెలె మరియు లో-ఫ్రీక్ెన్స్ అకనాండ్రింజ్‌మెంట్ |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | కీప్‌అలైవ్ మరియు ఐడిల్ టైమ్‌అవుట్            |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC గ్రూప్ మరియు పారిటీ ప్యాక్‌ెట్ల సంఖ్య    |
| `cc`                               | డిఫాల్ట్       | మార్గం ఆవకాశ నియంత్రణ కాన్ఫిగరేషన్           |

## పనితీరు మూల్యాంకనం వివరాలు

${ ./bench/detail.md }
