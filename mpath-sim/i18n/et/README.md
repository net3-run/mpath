# Deterministlik võrgu- ja NAT-emulaator

`mpath-sim` võimaldab mitmerajalistel protokolldel töötada täielikult mälus: virtuaalkell edastab diskreetseid sündmusi, 9-seisundiga NAT-üksus määrab kaardistused ja filtreerimise ning lingid rakendavad konfiguratsiooni kohaselt viivitust, kaotust ja kiirusepiirangut. Sama koodiga saab millisekunditega simuleerida minutite pikkuseid WAN-stsenaariume ning tulemused on reprodutseeritavad.

See ei seostu reaalsete võrgukaartidega ega sõltu asünkroonsest käituskeskkonnast, vaid pakub `SimWorld` kaudu juurdepääsu sõlmedele, sokettidele, linkidele ja läbistamise hostile, et ühiku- ja regressioonitestid saaksid neid otse juhtida.

## Kasutamine ja liidesed

```rust
//! Näitab deterministlikus virtuaalvõrgus käivitusõlmimise lõpuleviimist ja ühe voogu edastamist.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fikseeritud seeme tagab kaotuse, võnkumise ja ajastuse täieliku reprodutseeritavuse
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

  // Siduge virtuaalne sokett ja hankige serveri avalik aadress
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Edastage virtuaalset aega iga kord 2 ms võrra, kuni mõlemad pooled on käivitusõlmimise lõpetanud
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

  // Saatke voog ja lugege see vastaspoolel, seejärel lõpetage FIN-iga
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
  println!("Virtuaalajal {:?} saadi {} baiti", world.elapsed(), got.len());
  Ok(())
}
```

Täielik kood on saadaval aadressil [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` loob kloonitava maailma käepideme; sama seeme ja operatsioonide jada annavad alati samad tulemused.

- `add_node` / `add_node_with_nat`: lisab sõlme ja NAT-käitumise ning tagastab sõlme ID.
- `bind_socket` / `bind_socket_with_mtu`: seob sõlmele virtuaalse UDP- või TCP-soketi.
- `node_pub_addr`: tagastab sõlme avaliku aadressi pärast NAT-kaardistust.
- `set_node_profile` / `set_socket_profile`: asendab lingi parameetreid.
- `set_blackout` / `set_socket_blackout`: simuleerib lingi katkestust.
- `rebind_nat`: paneb sõlme vahetama avalikku IP-aadressi, et katvida rändlustoimingu stsenaariume.
- `node_stat`: loeb kumulatiivseid saadetud ja vastu võetud andmeid, kaotusi ning ECN-i lugemisi.
- `now` / `elapsed` / `advance_by` / `step`: edastab virtuaalset aega.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: pakettide püüdlus ja iga paketi päise jälitus.

### `LinkProfile`

Kirjeldab ühesuunalise lingi füüsilisi ja operaatoripõhiseid omadusi; vaikeväärtused vastavad puhtale 20 ms viivitusega lingile:

- `prop_delay`, `jitter`: levikuviivitus ja ühtlane võnkumine.
- `bw_bps`, `queue_byte_cap`: DropTaili kitsaskoha ribalaius ja järjekorra suuruse ülempiir.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ühe- või kahekiirusega märgitünn, mis võib pakette kaotada või märkida ECN-iga.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: sõltumatu kaotus ning Gilbert-Elliotti rühmitatud kaotus.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: pakettide ümberjärjestus ning raske sabaga viivituspiigid.
- `ack_compress_span`: ühendab väikesed ACK-id.
- `blackout`, `block_udp`, `mtu`: lingi katkestus, ainult UDP blokeerimine ja teekonna MTU must auk.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDeli aktiivne järjekorra juhtimine.
- `tcp_rto`: usaldusväärse TCP kanduri viivitus enne uuesti saatmist pärast segmendi kadumist.

`SimLinkStat` koondab igas suunas saadetud ja vastu võetud baitide ning pakettide arvu, samuti juhusliku kaotuse, järjekorra, märgitünni, NATi, MTU, CoDeli ja musta augu põhjustatud kaotused, ECN-i märgistused ning TCP uuesti saatmiste arvu.

### `SimNat`

`SimNat` on `NatType` järgi marsruutiv reaalne olekuüksus: koonilise NATi korral hoiab see otseteavest sõltumatuid kaardistusi, sümmeetrilise NATi korral määrab sihtpaari põhjal pordid ning rakendab vastavalt otseteavest sõltumatut, aadressisõltuvat ja pordisõltuvat sissetuleva liikluse filtreerimist. `with_port_range` võimaldab kaardistatavate portide vahemikku kitsendada või laiendada, et luua raskelt sümmeetrilise NATi stsenaariume.

### Seansside juhtimine

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: edastab ja võtab vastu andmeid ning käivitab kahe seansi taimereid.
- `drive_flow_li(world, flow_li, step)`: edastab korraga mitut `SimFlow` rühma, mis jagavad ühist kitsaskohasõlme.
- `run_pair(world, future_a, future_b, max_sim_dur)`: pärib virtuaalajas paralleelselt kahte future'it, mis sobib näiteks läbistamise asünkroonsete protsesside jaoks.

### Läbistamine ja relai

`world.host(node_id)` tagastab `SimPunchHost`-i, mis rakendab `mpath_punch::PunchHost`-i ja võimaldab reaalsetel läbistamisstrateegiatel simuleeritud sõlmedel töötada. `SimControlPair::new(world, ep_a, ep_b, one_way)` loob paari levikuviivitusega juhtkanaleid, mis täidavad ühtlasi `ControlChannel`-i ja `PunchSignal`-i.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` lisab mis tahes lingile 4-baidise `ChannelData` päise ja multipleksib relaiiliikluse kanalite järgi; `RelayQueue::push_drop_oldest` ja `PushOutcome` pakuvad piiratud järjekorda ning kaotamisstrateegiat, `ChannelDataHdr` vastutab aga päiste kodeerimise ja dekodeerimise eest.

### Pakettide püüdlus ja jälitus

`PcapWriter` võimaldab kirjutada libpcapi formaadis faile, mida saab Wiresharkis kontrollida; `SimPacketTrace` salvestab iga saadetud sõnumi sõlme, paketi tüübi, järjestusnumbri ja pikkuse, et kontrollida lisakulu ning FEC-i osakaalu.

### Seotud crate'd

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Testitav sans-I/O sessioon.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Lingi ja puhvri abstraktsioonid.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT-i tüübi määratlused.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Auke torgutamise strateegia käivitamine simuleeritud võõrustajal.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Sama sessiooni rakendus reaalajas töötavas keskkonnas.
