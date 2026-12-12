# Ákvarðanlegt net- og NAT-emulator

`mpath-sim` keyrir fjölleiðarprótókoll í hreinu minni: sýndartímaklukka ferrar samstæðar atburðir áfram, NAT-gátt með níu ástöndum ákveður vörpun og síun, og tengingar beita teflingu, pakkaþjófnaði og hraðatakmarkunum samkvæmt stillingum. Sama kóðagrunnur keyrir mínútna langar WAN-aðstæður á millisekúndum og niðurstöðurnar eru endurtektanlegar.

Það tengist hvorki raunverulegum netkortum né treystir á ósamstætt keyrsluumhverfi. Með `SimWorld` eru hnútar, sokklar, tengingar og gáttarhýsilar sýndarveruleikans opnaðir svo einingaprófunir og endurprófunartilvik geti stýrt þeim beint.

## Notkun og viðmót

```rust
//! Sýnir hvernig handþristur er ljúkað og streymu sent í ákvarðanlegu sýndarneti.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fast fræði tryggir að pakkaþjófnaður, sveifla og tímasetning séu fullkomlega endurtektanleg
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

  // Bindur sýndan sokk og fær almennt netfang þjóns
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Fær sýndartímann 2 ms áfram í hverri skrefi þar til báðir aðilar hafa lokið handþristi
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

  // Sendur streymu og les hana á móti endanum, lokar með FIN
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
  println!("Sýndartími {:?} – móttekin {} bítar", world.elapsed(), got.len());
  Ok(())
}
```

Heildarkóðinn er í [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` býr til afritanlegt heimilisföng. Sama fræði og söm aðgerðarröð gefa sömu niðurstöður.

- `add_node` / `add_node_with_nat`: Bætir hnút og NAT-hegðun við og skilar hnútkenningu.
- `bind_socket` / `bind_socket_with_mtu`: Bindur sýndan UDP- eða TCP-sokk við hnút.
- `node_pub_addr`: Fær almennt netfang hnúts eftir NAT-vörpun.
- `set_node_profile` / `set_socket_profile`: Skiptir um tengingareiginleika.
- `set_blackout` / `set_socket_blackout`: Líkir eftir tengingarbili.
- `rebind_nat`: Látur hnút skipta um almennt IP-fang til að líkja eftir færanleika milli neta.
- `node_stat`: Les samanlagða tölu sendra og móttekna pakka, pakkaþjófnað og ECN-tölu.
- `now` / `elapsed` / `advance_by` / `step`: Færir sýndartímann áfram.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Pökkatök og pakkaheðlaskráning fyrir hvern pakka.

### `LinkProfile`

Lýsir eiginleikum eina stefnu tengingar, bæði eðlisfræðilegum og rekstrarlegum; sjálfgefnir gildir tákna hreina 20 ms tengingu:

- `prop_delay`, `jitter`: Útbreiðslutefling og jafn dreifð sveifla.
- `bw_bps`, `queue_byte_cap`: DropTail-þröskuldabandbreidd og hámarkstærð röðunar.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Einn eða tveggja hraða táknbútur, getur ýmist fargað pökkum eða merkt þá með ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Óháður pakkaþjófnaður og Gilbert-Elliott-samfelldur pakkaþjófnaður.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Óraðaðir pakkar og langhalaðir teflingutindar.
- `ack_compress_span`: Sameinar litla ACK-pakka.
- `blackout`, `block_udp`, `mtu`: Tengingarbill, hindrun aðeins á UDP og MTU-svartur holur í leið.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel virk röðunarstýring.
- `tcp_rto`: Biðtími endursendingar þegar áreiðanlegur TCP-flutningur missir segment.

`SimLinkStat` tekur saman fjölda sendra og móttekna bíta og pakka í hvorri átt, ásamt pakkaþjófnaðarskýringum (slembilegir atburðir, röðun, táknbútur, NAT, MTU, CoDel, svartar holur) og ECN-merkingum, TCP-endursendingatölu.

### `SimNat`

`SimNat` er raunveruleg ástöndugátt sem beinir umferð samkvæmt `NatType`: fyrir keilulaga NAT heldur hún utan um endapunktaóháðar vörpunir, en fyrir samhverfa NAT úthlutar hún höfum samkvæmt tilgangstuplu og útfærir að jafnaði endapunktaóháða, netfangstengda og höftengda innkomusíun. `with_port_range` getur þrengt eða víkkað vörpunarhafasvið til að skapa erfið samhverf aðstæður.

### Stýra samspjalli

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Færir sendingar, móttökur og tímara eins samspjallara áfram.
- `drive_flow_li(world, flow_li, step)`: Færir fleiri `SimFlow`-hópa áfram samtímis, þeir deila sama þröskuldshnúti.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Kallar tvö future reglulega samhliða á sýndartíma; hentar fyrir ósamstæð ferli svo sem gáttaropnun.

### Gáttaropnun og endurvarpa

`world.host(node_id)` skilar `SimPunchHost` sem útfærir `mpath_punch::PunchHost`, svo raunverulegar gáttaropnunaraðferðir geti keyrt á sýndarhnútum. `SimControlPair::new(world, ep_a, ep_b, one_way)` býr til pör af stýrslóðum með útbreiðsluteflingu og útfærir bæði `ControlChannel` og `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` bætir 4 bíta `ChannelData`-haus við hvaða tengingu sem er og endurvarpar umferð eftir rás; `RelayQueue::push_drop_oldest` og `PushOutcome` veita takmarkaða röð og reglur um förgun, en `ChannelDataHdr` sér um kóðun og afkóðun hausanna.

### Pökkatök og ferðaskráning

`PcapWriter` getur skrifað út í libpcap-formi til þægja við athugun með Wireshark; `SimPacketTrace` skráir hnút, tegund pakka, raðnúmer og stærð hvers sendra pakkaburðs, sem nýtist til að sannreyna eyðslu og FEC-hlutföll.

### Tengdar crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Prófuð sans-I/O-samræða.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Fráskilningur á tengslum og bufferum.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Skilgreining á NAT-gerðum.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Keyrsla á holhogsstefnu á hermaðum gistaþjóni.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Útfærsla sömu samræðu á raunverulegum keyrsluumhverfi.
