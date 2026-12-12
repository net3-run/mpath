# Mtandao wa Deterministi na Simuleta ya NAT

`mpath-sim` huwezesha itifaki za njia nyingi kufanya kazi katika kumbukumbu pekee: saa ya kidijitali husukuma matukio ya kutenganishwa, lango la NAT lenye hali 9 huamua uunganishaji na uchujaji, viungo hutumia ucheleweshaji, upotevu wa pakiti na ukomo wa kasi kulingana na usanifu, na msimbo huo huo unaweza kukamilisha hali za WAN za kiwango cha dakika ndani ya milisekondi huku matokeo yakirudiwa kwa uhakika.

Haifungwi kwenye kadi halisi za mtandao, wala hutegemea mazingira ya utekelezaji ya asinkroni; kupitia `SimWorld`, huficha vuguvugu, soketi, viungo na mwenyeji wa kupiga tundu, ili majaribio ya kitengo na kesi za marejeesho ziweze kuendesha moja kwa moja.

## Matumizi na Vifaa

```rust
//! Onyesha jinsi ya kukamilisha mikono na kutuma mtiririko mmoja katika mtandao wa kidijitali wa deterministi.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Mbegu thabiti huwezesha upotevu wa pakiti, mtikisiko na mpangilio wa muda kurudiwa kikamilifu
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

  // Funga soketi ya kidijitali, kisha chukua anwani ya umma ya upande wa seva
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Sukuma muda wa kidijitali kwa ms 2 kila mara hadi pande zote mbili zikamilishe mikono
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

  // Tuma mtiririko mmoja na uuli upande mwingine, kisha umalize kwa FIN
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
  println!("Muda wa kidijitali {:?} umeipokea baiti {}", world.elapsed(), got.len());
  Ok(())
}
```

Msimbo kamili uone kwenye [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` huunda kitufe cha ulimwengu kinachoweza kugeuzwa; mbegu na mfuatano uleule wa matendo hutoa matokeo yale yale.

- `add_node` / `add_node_with_nat`: huozeza vuguvugu na tabia za NAT, hurudisha utambulisho wa vuguvugu.
- `bind_socket` / `bind_socket_with_mtu`: hufunga soketi ya kidijitali ya UDP au TCP kwenye vuguvugu.
- `node_pub_addr`: huchukua anwani ya umma ya vuguvugu baada ya kupitia uunganishaji wa NAT.
- `set_node_profile` / `set_socket_profile`: hubadilisha vigezo vya kiungo.
- `set_blackout` / `set_socket_blackout`: huiga ukatizikaji wa kiungo.
- `rebind_nat`: huifanya vuguvugu kubadili anwani yake ya IP ya umma, ikiwemo hali za uhamishaji.
- `node_stat`: huijilisha jumla ya data iliyotumwa na kupokelewa, pakiti zilizopotea na hesabu za ECN.
- `now` / `elapsed` / `advance_by` / `step`: husukuma muda wa kidijitali.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: kutambua pakiti na kurekodi njia ya vichwa vya kila pakiti.

### `LinkProfile`

Huelezea sifa za kimwili na za mtoa huduma za kiungo cha upande mmoja; thamani chaguo-msingi ni kiungo safi cha ms 20:

- `prop_delay`, `jitter`: ucheleweshaji wa usambazaji na mtikisiko usio na mabadiliko.
- `bw_bps`, `queue_byte_cap`: upana bendera wa kizuizi cha DropTail na kikomo cha foleni.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: chombo cha tokeni cha kasi moja au mbili, kinachoweza kupoteza pakiti au kuweka alama ya ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: upotevu huru wa pakiti na upotevu wa mabadiliko wa Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: upangaji wa pakiti vibaya na milio ya ucheleweshaji yenye miguu mizito.
- `ack_compress_span`: kuunganisha ACK ndogo.
- `blackout`, `block_udp`, `mtu`: ukatizikaji wa kiungo, kuzuia UDP pekee na shimo jeusi la MTU la njia.
- `codel_target`, `codel_interval`, `codel_ecn`: usimamizi wa foleni wa utendakazi wa CoDel.
- `tcp_rto`: muda wa kusubiri kwa urejeshaji baada ya sehemu ya mzigo wa TCP thabiti kupotea.

`SimLinkStat` hujumlisha idadi ya baiti na pakiti zilizotumwa na kupokelewa kwa kila upande, pamoja na sababu za upotevu kama vile nasibu, foleni, chombo cha tokeni, NAT, MTU, CoDel na shimo jeusi, alama za ECN na idadi ya urejeshaji wa TCP.

### `SimNat`

`SimNat` ni lango lenye hali halisi linaloelekezwa kulingana na `NatType`: linaendeleza uunganishaji usiotegemea mwisho kwa NAT ya koni, hutoa port kwa kila tupu ya shabaha kwa NAT ya ulinganifu, na hutekeleza uchujaji wa kuingia usiotegemea mwisho, unaoegemea anwani na unaoegemea port. `with_port_range` inaweza kupunguza au kupanua nafasi ya port za uunganishaji ili kuunda hali kali za ulinganifu.

### Kuendesha Mazungumzo

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: husukuma uwasilishaji, upokeaji na majeraha ya jozi ya mazungumzo.
- `drive_flow_li(world, flow_li, step)`: husukuma kwa wakati mmoja makundi mengi ya `SimFlow` yanayoshiriki vuguvugu lilelile la kizuizi.
- `run_pair(world, future_a, future_b, max_sim_dur)`: hupima kwa mfululizo future mbili kwenye muda wa kidijitali, jambo linalofaa kwa mchakato usio wa asinkroni kama kupiga tundu.

### Kupiga Tundu na Uratibu

`world.host(node_id)` hurudisha `SimPunchHost`, inayotekeleza `mpath_punch::PunchHost`, na kuwezesha mikakati halisi ya kupiga tundu kufanya kazi kwenye vuguvugu vya uigaji. `SimControlPair::new(world, ep_a, ep_b, one_way)` huunda jozi ya njia za udhibiti zenye ucheleweshaji wa usambazaji, huku ikitekeleza `ControlChannel` na `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` huongeza kichwa cha `ChannelData` cha baiti 4 kwenye kiungo chochote na kugawanya trafiki ya uratibu kwa njia ya kiungo; `RelayQueue::push_drop_oldest` na `PushOutcome` hutoa foleni yenye kikomo na sera ya kuondoa, huku `ChannelDataHdr` ikishughulikia uandishi na kutenganisha vichwa.

### Kutambua Pakiti na Njia

`PcapWriter` inaweza kuandika katika muundo wa libpcap ili iwe rahisi kukagua kwa Wireshark; `SimPacketTrace` hurekodi vuguvugu, aina ya pakiti, namba ya mpangilio na urefu wa kila ujumbe uliotumwa, ili kuthibitisha gharama na uwiano wa FEC.

### Crate Zinazohusiana

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Kikao cha sans-I/O kinachopimwa.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Ufahamu wa kiungo na kimbilio.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Ufafanuzi wa aina za NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Kutekeleza mkakati wa kupiga mshavu kwenye mwenyeji wa majaribio.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Utekelezaji wa kikao kilekile kwenye runtime halisi.
