# Deterministiskt nätverks- och NAT-emulator

`mpath-sim` låter multipath-protokoll köras helt i minnet: en virtuell klocka driver diskreta händelser, en NAT-gateway med 9 tillstånd bestämmer mappningar och filtrering, och länkar tillämpar konfigurerad fördröjning, paketförlust och hastighetsbegränsning. Samma kod kan köra minuters WAN-scenarier på några millisekunder med reproducerbara resultat.

Den är inte bunden till några fysiska nätverkskort och inte heller beroende av asynkrona körtider. Genom `SimWorld` exponeras noder, sockets, länkar och NAT-traversalvärdar så att enhetstester och regressionstester kan styras direkt.

## Användning och gränssnitt

```rust
//! Demonstrerar att genomföra en handskakning och överföra en ström i ett deterministiskt virtuellt nätverk.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Ett fast seed gör paketförlust, jitter och tidslinje helt reproducerbara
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

  // Bind en virtuell socket och hämta serverns publika adress
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Förskjut den virtuella tiden med 2 ms varje gång tills båda sidor har slutfört handskakningen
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

  // Skicka en ström och läs den på motsatt sida, avsluta slutligen med FIN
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
  println!("Virtuell tid {:?} mottog {} byte", world.elapsed(), got.len());
  Ok(())
}
```

Se [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) för fullständig kod.

### `SimWorld`

`SimWorld::new(seed)` skapar ett klonbart världsobjekt; samma seed och operationssekvens ger samma resultat.

- `add_node` / `add_node_with_nat`: lägger till en nod och dess NAT-beteende och returnerar nod-ID:n.
- `bind_socket` / `bind_socket_with_mtu`: binder en virtuell UDP- eller TCP-socket på en nod.
- `node_pub_addr`: hämtar nodens publika adress efter NAT-mappning.
- `set_node_profile` / `set_socket_profile`: ersätter länkparametrar.
- `set_blackout` / `set_socket_blackout`: simulerar länkavbrott.
- `rebind_nat`: låter noden byta publik IP-adress för att simulera roaming-scenarier.
- `node_stat`: läser ackumulerade sändnings- och mottagningsvärden, paketförlust samt ECN-räkningar.
- `now` / `elapsed` / `advance_by` / `step`: förskjuter den virtuella tiden.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: fånga paket och spåra paketheaders.

### `LinkProfile`

Beskriver de fysiska och operatörsrelaterade egenskaperna för en enkelriktad länk; standardvärdena motsvarar en ren länk med 20 ms fördröjning:

- `prop_delay`, `jitter`: propageringsfördröjning och jämn jitter.
- `bw_bps`, `queue_byte_cap`: DropTail-flaskhalsbandbredd och kögräns.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: en- eller tvåhastighets token bucket som kan kasta paket eller sätta ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: oberoende paketförlust samt Gilbert-Elliott-burstförlust.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: oordning samt tungsvansade fördröjningstoppar.
- `ack_compress_span`: slår ihop små ACK.
- `blackout`, `block_udp`, `mtu`: länkavbrott, blockera endast UDP samt MTU-blackhole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel för aktiv köhantering.
- `tcp_rto`: väntetiden för återutsändning efter att ett TCP-paket gått förlorat.

`SimLinkStat` sammanfattar antalet sända och mottagna byte/paket i varje riktning samt orsaker till paketförlust såsom slumpmässig förlust, kö, token bucket, NAT, MTU, CoDel och blackhole, tillsammans med ECN-markeringar och TCP-återutsändningar.

### `SimNat`

`SimNat` är en gateway med verkligt tillstånd som dirigerar enligt `NatType`: för koniska NAT:er underhåller den ändpunktsoberoende mappningar, medan den för symmetriska NAT:er allokerar portar baserat på destinations-tupler. Den implementerar även ändpunktsoberoende, adressberoende respektive porteberoende inkommande filtrering. `with_port_range` kan begränsa eller vidga mappningsportarnas utrymme för att skapa hårt symmetriska scenarier.

### Driva sessioner

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: driver sändning, mottagning och timers för ett par sessioner.
- `drive_flow_li(world, flow_li, step)`: driver flera `SimFlow`-grupper samtidigt, med delad flaskhalsnod.
- `run_pair(world, future_a, future_b, max_sim_dur)`: pollar två futures parallellt i virtuell tid, lämpligt för asynkrona flöden som NAT-traversal.

### NAT-traversal och reläer

`world.host(node_id)` returnerar en `SimPunchHost` som implementerar `mpath_punch::PunchHost`, vilket låter verkliga NAT-traversalstrategier köras på simulerade noder. `SimControlPair::new(world, ep_a, ep_b, one_way)` skapar ett par kontrollkanaler med propageringsfördröjning och implementerar både `ControlChannel` och `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` lägger till en 4-byte `ChannelData`-header på valfri länk och multipleksar relätrafik enligt kanal; `RelayQueue::push_drop_oldest` och `PushOutcome` tillhandahåller en begränsad kö med policy för att kasta paket, medan `ChannelDataHdr` sköter kodning och avkodning av headers.

### Paketfångst och spårning

`PcapWriter` kan skriva ut i libpcap-format, vilket underlättar inspektion med Wireshark; `SimPacketTrace` registrerar nod, pakettyp, sekvensnummer och längd för varje skickat paket, vilket används för att verifiera overhead och FEC-förhållande.

### Relaterade crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): den sans-I/O-session som testas.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraktioner för länkar och buffring.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): definitioner av NAT-typer.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): körning av hålslagsstrategier på en simulerad värd.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): implementering av samma session i en verklig körningsmiljö.
