# Deterministisk netværks- og NAT-simulator

`mpath-sim` lader multipath-protokoller køre udelukkende i hukommelsen: en virtuel klokke fremskyder diskrete hændelser, en NAT-gateway med 9 tilstande afgør mapping og filtrering, og forbindelser påfører konfigureret forsinkelse, pakketab og hastighedsbegrænsning. Samme kode kan på få millisekunder afvikle WAN-scenarier, der varer flere minutter, med reproducerbare resultater.

Den er ikke knyttet til fysiske netværkskort og er heller ikke afhængig af en asynkron kørselsruntime. Gennem `SimWorld` eksponerer den noder, sockets, forbindelser og hole-punching-værter, så enhedstests og regressionstests kan styre dem direkte.

## Brug og grænseflader

```rust
//! Demonstrerer, hvordan man gennemfører et håndtryk og overfører en strøm i et deterministisk virtuelt netværk.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Et fast seed gør pakketab, jitter og timing fuldt reproducerbare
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

  // Bind en virtuel socket, og hent serverens offentlige adresse
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Fremskridt den virtuelle tid med 2 ms ad gangen, indtil begge sider har gennemført håndtrykket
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

  // Send en strøm, læs den på modtagersiden, og afslut til sidst med FIN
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
  println!("Virtuel tid {:?} modtog {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

Se den fulde kode i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` opretter et klonbart world-handle; det samme seed og den samme række operationer giver det samme resultat.

- `add_node` / `add_node_with_nat`: Føj en node og dens NAT-adfærd til; returnerer node-ID'et.
- `bind_socket` / `bind_socket_with_mtu`: Bind en virtuel UDP- eller TCP-socket på en node.
- `node_pub_addr`: Hent nodeens offentlige adresse efter NAT-mapping.
- `set_node_profile` / `set_socket_profile`: Udskift forbindelsesparametre.
- `set_blackout` / `set_socket_blackout`: Simuler et forbindelsesafbud.
- `rebind_nat`: Få noden til at skifte offentlig IP og derved overskrive roaming-scenarier.
- `node_stat`: Læs kumulerede tællinger for sendt og modtaget data, pakketab og ECN.
- `now` / `elapsed` / `advance_by` / `step`: Fremskridt den virtuelle tid.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Pakkefange og spor af hvert pakkehoved.

### `LinkProfile`

Beskriver de fysiske og operatørspecifikke egenskaber ved en enkeltretningsforbindelse; standardværdierne svarer til en ren forbindelse med 20 ms forsinkelse:

- `prop_delay`, `jitter`: Propageringsforsinkelse og jævn jitter.
- `bw_bps`, `queue_byte_cap`: DropTail-bundhalsens båndbredde og køens maksimumsstørrelse.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: En- eller tohastigheds-tokenbøtter, der kan kassere pakker eller markere ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Uafhængigt pakketab samt Gilbert-Elliott-baseret burst-pakketab.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Uorden og heavy-tail-toppe i forsinkelsen.
- `ack_compress_span`: Sammenføj små ACK'er.
- `blackout`, `block_udp`, `mtu`: Forbindelsesafbud, blokering af kun UDP samt et MTU-blackhole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel til aktiv køstyring.
- `tcp_rto`: Ventetiden for genudsendelse efter tab af et TCP-segment på en pålidelig transport.

`SimLinkStat` sammenfatter antallet af sendte og modtagne bytes og pakker i hver retning samt årsager til pakketab såsom tilfældige tab, køer, tokenbøtter, NAT, MTU, CoDel og blackholes, ligesom den tæller ECN-mærkninger og TCP-genudsendelser.

### `SimNat`

`SimNat` er en gateway med faktisk tilstand, der routerer efter `NatType`: Den opretholder endpoint-uafhængige mappings for cone-NAT, tildeler porte efter destinations-tupler for symmetrisk NAT og implementerer henholdsvis endpoint-uafhængig, adresseafhængig og porteafhængig indgående filtrering. `with_port_range` kan indsnævre eller udvide området for mappede porte for at skabe hårdt symmetriske scenarier.

### Styring af sessioner

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Fremskridt sendning, modtagelse og timere for et sessionspar.
- `drive_flow_li(world, flow_li, step)`: Fremskridt flere `SimFlow`-grupper samtidigt, så de deler samme bundhalsnode.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Poller to futures parallelt i virtuel tid; egnet til asynkrone processer såsom hole punching.

### Hole punching og relæ

`world.host(node_id)` returnerer en `SimPunchHost`, der implementerer `mpath_punch::PunchHost`, så reelle hole-punching-strategier kan køre på simulerede noder. `SimControlPair::new(world, ep_a, ep_b, one_way)` opretter et par kontrolkanaler med propageringsforsinkelse og implementerer både `ControlChannel` og `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` føjer et 4-byte `ChannelData`-hoved til enhver forbindelse og multiplekserer relætrafikken efter kanal; `RelayQueue::push_drop_oldest` og `PushOutcome` leverer en begrænset kø med kasseringspolitik, mens `ChannelDataHdr` står for kodning og afkodning af hovedet.

### Pakkefange og spor

`PcapWriter` kan skrive til libpcap-formatet, så det er nemt at undersøge data med Wireshark; `SimPacketTrace` registrerer node, pakketype, sekvensnummer og længde for hver afsendt pakke, hvilket kan bruges til at validere overhead og FEC-forhold.

### Relaterede crates

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Den sans-I/O-session, der testes.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstraktioner for forbindelser og buffere.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definitioner af NAT-typer.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Kører hulbankestrategier på en simuleret vært.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementering af den samme session på en reel runtime.
