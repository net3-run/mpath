# Детерминирован желі мен NAT эмуляторы

`mpath-sim` көп жолды протоколдарды тек жедел жадыда іске қосады: виртуалды сағат дискретті оқиғаларды ілгеріледі, 9 күйлі NAT шлюзі картау мен сүзуді анықтайды, ал байланыстар конфигурацияға сәйкес кідіріс, пакет жоғалту және жылдамдық шектеуін қолданады; бірдей код бірнеше миллисекунд ішінде минуттық деңгейдегі WAN сценарийін орындап, нәтижені қайта шығара алады.

Ол нақты желі картасына байланбайды және асинхронды орындау ортасына тәуелді емес; `SimWorld` арқылы түйіндерді, сокеттерді, байланыстарды және тесік ашу хосттарын ұсынып, оларды бірлік және регрессиялық тесттер тікелей басқара алады.

## Қолдану және интерфейстер

```rust
//! Детерминирован виртуалды желіде қол алысу аяқталып, бір ағын жіберілетінін көрсетеді.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Бекітілген бастапқы мәндер пакет жоғалтуын, джиттерді және уақытталуды толық қайта шығаруға мүмкіндік береді
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Виртуалды сокетке байланысып, сервердің ашық интернет-адресін алу
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Екі жақ та қол алысуды аяқтағанша виртуалды уақытты әр жолы 2 ms-ке ілгерілету
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Бір ағынды жіберіп, қарсы жақта оқу, соңында FIN-мен аяқтау
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Виртуалды уақыт {:?} кезінде {} байт қабылданды", world.elapsed(), got.len());
  Ok(())
}
```

Толық кодты [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) мекенжайынан табуға болады.

### `SimWorld`

`SimWorld::new(seed)` клондалатын әлем ұстағышын жасайды; бірдей бастапқы мәндер мен әрекеттер тізбегі бірдей нәтиже береді.

- `add_node` / `add_node_with_nat`: түйінді және оның NAT мінез-құлқын қосып, түйін ID-сін қайтарады.
- `bind_socket` / `bind_socket_with_mtu`: түйінде виртуалды UDP немесе TCP сокетін байланыстырады.
- `node_pub_addr`: түйіннің NAT арқылы картаған ашық интернет-адресін алады.
- `set_node_profile` / `set_socket_profile`: байланыс параметрлерін ауыстырады.
- `set_blackout` / `set_socket_blackout`: байланыс үзілісін модельдейді.
- `rebind_nat`: түйіннің ашық IP-адресін ауыстырып, роуминг сценарийін қамтиды.
- `node_stat`: жинақталған жіберу-қабылдау, пакет жоғалту және ECN санақтарын оқиды.
- `now` / `elapsed` / `advance_by` / `step`: виртуалды уақытты ілгерілетеді.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: пакеттерді қадағалау және әр пакет басқосының трекін алу.

### `LinkProfile`

Бір бағытты байланыстың физикалық және операторлық сипаттамаларын сипаттайды; стандартты мәндер — 20 ms-тік таза байланыс:

- `prop_delay`, `jitter`: таралу кідірісі және біркелкі джиттер.
- `bw_bps`, `queue_byte_cap`: DropTail шектеуші өткізу қабілеті және кезектің ең жоғарғы көлемі.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: бір немесе екі жылдамдықты жетондық шелек; пакеттерді жоғалту немесе ECN белгілеу мүмкін.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: тәуелсіз пакет жоғалту және Gilbert-Elliott жүйесіндегі топтастырылған жоғалту.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: ретсіздік және ауыр құйрықты кідіріс шоғырлары.
- `ack_compress_span`: шағын ACK-терді біріктіру.
- `blackout`, `block_udp`, `mtu`: байланыс үзілісі, тек UDP-ны бұғаттау және жол MTU «қара құрдығы».
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel белсенді кезек басқаруы.
- `tcp_rto`: сенімді TCP тасымалдаушысында сегмент жоғалғаннан кейін қайта жіберуді күту уақыты.

`SimLinkStat` әр бағыт бойынша жіберілген және қабылданған байт/пакет санын, сондай-ақ кездейсоқ, кезек, жетондық шелек, NAT, MTU, CoDel және «қара құрдық» себептерімен жоғалған пакеттерді, ECN белгілері мен TCP қайта жіберу санын қорытындылайды.

### `SimNat`

`SimNat` — `NatType` бойынша бағыттаушы нақты күй шлюзі: конустық NAT үшін нысаналық тәуелсіз картауларды сақтайды, симметриялық NAT үшін мақсатты кортеждер бойынша порттарды бөледі және тиісінше нысаналық тәуелсіз, адреске тәуелді және портқа тәуелді кіру сүзгілерін іске асырады. `with_port_range` картау порттары кеңістігін тарай немесе кеңейтеді, бұл қатты симметриялық сценарийлерді жасауға мүмкіндік береді.

### Сессияларды басқару

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: бір сессия жұбының жіберу-қабылдауын және таймерлерін ілгерілетеді.
- `drive_flow_li(world, flow_li, step)`: бір шектеуші түйінді бөлісетін бірнеше `SimFlow` топтамасын бір мезгілде ілгерілетеді.
- `run_pair(world, future_a, future_b, max_sim_dur)`: виртуалды уақытта екі future-ді қатар іздейді; тесік ашу сияқты асинхронды процестерге қолайлы.

### Тесік ашу және ретрансляция

`world.host(node_id)` `SimPunchHost` нысанын қайтарады; ол `mpath_punch::PunchHost` интерфейсін іске асырып, нақты тесік ашу стратегияларын модельденген түйіндерде іске қосады. `SimControlPair::new(world, ep_a, ep_b, one_way)` таралу кідірісі бар бақылау арнасының жұбын жасайды және `ControlChannel` пен `PunchSignal` интерфейстерін бірге іске асырады.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` кез келген байланысқа 4 байттық `ChannelData` басқосын қосып, ретрансляциялық трафикті арналар бойынша мультиплекстейді; `RelayQueue::push_drop_oldest` пен `PushOutcome` шектелген кезек пен жою стратегиясын ұсынады, ал `ChannelDataHdr` басқос кодтауы мен декодтауын қамтамасыз етеді.

### Пакеттерді қадағалау және трек

`PcapWriter` libpcap форматында жазуға мүмкіндік береді, сондықтан Wireshark арқылы тексеруге ыңғайлы; `SimPacketTrace` жіберілген әр хабарлама үшін түйінді, пакет түрін, реттік нөмірін және ұзындығын жазып алып, растау шығындары мен FEC үлесін бағалауға мүмкіндік береді.

### Байланысты crate-тар

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Тестіленетін sans-I/O сессиясы.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Арна мен буфер абстракциялары.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT түрлерінің анықтамалары.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Эмуляцияланған хостта тесік ашу стратегиясын орындау.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Осы сессияның нақты іске қосу ортасындағы іске асырылуы.
