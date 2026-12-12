# Deterministično omrežje in simulator NAT

`mpath-sim` omrežja več poti poganja zgolj v pomnilniku: virtualna ura napreduje skozi diskretne dogodke, 9-stanjevski NAT-podajnik določa preslikave in filtriranje, povezave pa po konfiguraciji uvajajo zakasnitev, izgubo paketov in omejitev pasovne širine. Z isto izvorno kodo je mogoče v milisekundah izvesti večminutne scenarije WAN, rezultati pa so ponovljivi.

Ne povezuje se z resničnimi omrežnimi karticami niti ni odvisen od asinhronih runtimeov. Prek `SimWorld` izpostavlja vozlišča, vtičnice, povezave in gostitelje za prebijanje, ki jih lahko neposredno poganjajo enotni in regresijski testi.

## Uporaba in vmesniki

```rust
//! Prikaz izvedbe ročice in prenosa enega toka v determinističnem virtualnem omrežju.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fikšno seme zagotavlja popolno ponovljivost izgube paketov, nihanja in časovnega zaporedja.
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

  // Vezanje virtualne vtičnice in pridobitev javnega naslova strežnika.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Vsakič napredujemo za 2 ms virtualnega časa, dokler obe strani ne izvedeta ročice.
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

  // Pošljemo tok, ga preberemo na nasprotni strani in ga na koncu zaključimo s FIN.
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
  println!("Virtualni čas {:?} sprejeto {} B", world.elapsed(), got.len());
  Ok(())
}
```

Celotna koda je na voljo v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` ustvari klonirljivo ročico sveta; enako seme in zaporedje operacij povzročita enake rezultate.

- `add_node` / `add_node_with_nat`: doda vozlišče oziroma vozlišče z NAT-om in vrne njegovo ID.
- `bind_socket` / `bind_socket_with_mtu`: na vozlišču veže virtualno vtičnico UDP ali TCP.
- `node_pub_addr`: pridobi javni naslov vozlišča po preslikavi NAT.
- `set_node_profile` / `set_socket_profile`: nadomesti parametre povezave.
- `set_blackout` / `set_socket_blackout`: simulira prekinitev povezave.
- `rebind_nat`: vozlišču dodeli nov javni IP, kar posnema scenarije prehajanja.
- `node_stat`: prebere kumulativne števce poslanih in prejetih podatkov, izgubljenih paketov ter oznak ECN.
- `now` / `elapsed` / `advance_by` / `step`: napreduje virtualni čas.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: zajemanje paketov in sledenje glavam posameznih paketov.

### `LinkProfile`

Opisuje fizikalne in operaterske značilnosti enosmerne povezave; privzete vrednosti ustrezajo brezhibni povezavi z zakasnitvijo 2

- `prop_delay`, `jitter`: zakasnitev prenosa in enakomeren jiter.
- `bw_bps`, `queue_byte_cap`: sklena pasovna širina in zgornja meja vrste DropTail.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ednokraten ali dvojni kodelni kos; lahko odvrže pakete ali označi ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: neodvisno odvrzanje paketov in izbruhi Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: neurejen vrstni red in vrhovi zakasnitve s težim repom.
- `ack_compress_span`: združevanje majhnih ACK potrdil.
- `blackout`, `block_udp`, `mtu`: prekinitev povezave, blokada le UDP, črna luknja potnega MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: proaktivno upravljanje vrste CoDel.
- `tcp_rto`: čakalni čas za ponovni prenos po izgubi segmenta na zanesljivem TCP prenašalniku.

`SimLinkStat` povzame število prejetih in poslanih bajtov/paketov v vsaki smeri ter vzroke za odvrzanje paketov (naključno, vrsta, kodelni kos, NAT, MTU, CoDel, črna luknja), oznake ECN in število ponovnih prenosov TCP.

### `SimNat`

`SimNat` je pravi stanjastni vratni izraz, usmerjen po `NatType`: za stožčast NAT vzdržuje končno neodvisna preslikanja, za simetričen NAT dodeljuje porte po ciljni n-tici ter ločeno implementira končno neodvisno, naslovno povezano in portno povezano vhodno filtriranje. `with_port_range` omogoča ož

### Vodenje sej

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：pomika naprej oddajanje, sprejemanje in časovnike za par sej.
- `drive_flow_li(world, flow_li, step)`：sočasno pomika naprej več skupin `SimFlow`, ki si delijo isto ožje grlo.
- `run_pair(world, future_a, future_b, max_sim_dur)`：na navideznem času sočasno preverja dva future-ja, kar je primerno za asinhrona postopka, kot je prebijanje.

### Prebijanje in reliranje

`world.host(node_id)` vrne `SimPunchHost`, ki implementira `mpath_punch::PunchHost`, kar omogoči izvajanje dejanskih strategij prebijanja na simulacijskih vozliščih. `SimControlPair::new(world, ep_a, ep_b, one_way)` ustvari par kontrolnih kanalov s zamiko širjenja in hkrati implementira `ControlChannel` ter `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` poljubni povezavi doda 4-bajtno glavo `ChannelData` in po kanalih multipleksira relejski promet; `RelayQueue::push_drop_oldest` in `PushOutcome` zagotavljata omejeno čakalno vrsto in strategijo zavrnitve, `ChannelDataHdr` pa skrbi za kodiranje in dekodiranje glav.

### Snemanje paketov in sledi

`PcapWriter` lahko zapiše v format libpcap, kar olajša pregled s programom Wireshark; `SimPacketTrace` beleži vozlišče, vrsto paketa, zaporedno številko in dolžino vsakega poslanega paketa ter se uporablja za preverjanje stroškov in deleža FEC.

### Sorodne crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：sans-I/O seja, ki se testira.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstrakcija povezave in predpomnjikov.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definicije tipov NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Izvajanje strategije prebijanja luknje na simuliranem gostitelju.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Izvedba iste seje v resničnem izvedbenem okolju.
