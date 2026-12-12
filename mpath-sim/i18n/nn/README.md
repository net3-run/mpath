# Deterministisk nettverks- og NAT-emulator

`mpath-sim` køyrer fleirvegprotokollar i reint minne: eit virtuelt klokkeslag fører diskrete hendingar framover, ei NAT-gateway med 9 tilstandar avgjer kartlegging og filtrering, og lenkjer pålegg forsinking, pakketap og bandbreiddsbegrensing etter konfigurasjonen. Same kodegrunnlag kan på millisekund fullføre WAN-scenario over fleire minutt, med reproduserbare resultat.

Han er ikkje knytt til faktiske nettverkskort og er heller ikkje avhengig av asynkron køyretid. Gjennom `SimWorld` stiller han nodar, socketar, lenkjer og vertar for hole punching til rådvelde, slik at enhetstestar og regresjonstestar kan styre han direkte.

## Bruk og grensesnitt

```rust
//! Demonstrerer korleis ein fullfører handhelsing og overfører ein straum i eit deterministisk virtuelt nettverk.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fast frø gjer pakketap, jitter og tidspunkt fullt reproduserbare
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

  // Bind ein virtuell socket og henta den offentlege adressa til tenaren
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Fyr fram den virtuelle tida med 2 ms kvar gong, til begge sider har fullført handhelsinga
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

  // Send ein straum, les han på motparten, og avslutt til slutt med FIN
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
  println!("Virtuell tid {:?} mottok {} byte", world.elapsed(), got.len());
  Ok(())
}
```

Heile kodegrunnlaget finst i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` opprettar eit klonbart verdsobjekt; same frø og operasjonsrekkje gir same resultat.

- `add_node` / `add_node_with_nat`: legg til ein node og NAT-atferd og returnerer node-ID-en.
- `bind_socket` / `bind_socket_with_mtu`: bind ein virtuell UDP- eller TCP-socket på ein node.
- `node_pub_addr`: hentar den offentlege adressa til ein node etter NAT-kartlegging.
- `set_node_profile` / `set_socket_profile`: erstatt lenkjeinnstillingane.
- `set_blackout` / `set_socket_blackout`: simulerer lenkeavbrot.
- `rebind_nat`: får ein node til å skifte offentleg IP-adresse, noko som dekkjer roaming-scenario.
- `node_stat`: les kumulativ statistikk for sendt og mottatt data, pakketap og ECN.
- `now` / `elapsed` / `advance_by` / `step`: fører den virtuelle tida framover.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: pakkfangst og spor med hovud for kvar pakke.

### `LinkProfile`

Skildrar dei fysiske eigenskapane og operatørkarakteristikkane til ein einvegslenkje; standardverdiane representerer ei rein lenkje med 20 ms forsinking:

- `prop_delay`, `jitter`: propageringsforsinking og jamn jitter.
- `bw_bps`, `queue_byte_cap`: DropTail-bottleneck-bandbreidd og maksimal køstorleik.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ein- eller tofarts tokenbøtte som kan droppa pakkar eller setja ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: uavhengig pakketap og Gilbert-Elliott-burstpakketap.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: omordning og forsinkingspikar med tung hale.
- `ack_compress_span`: slår saman små ACK-ar.
- `blackout`, `block_udp`, `mtu`: lenkeavbrot, blokkering berre av UDP og MTU-blackhole.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel for aktiv køstyring.
- `tcp_rto`: ventetida før gjenutsending etter at eit TCP-segment er mista over ein påliteleg transport.

`SimLinkStat` samla statistikk for sendt og mottatt byte/pakkar i kvar retning, i tillegg til årsaker til pakketap som tilfeldige hendingar, køar, tokenbøtter, NAT, MTU, CoDel og blackholes, ECN-merking og teljingar for TCP-gjenutsendingar.

### `SimNat`

`SimNat` er ein gate med faktisk tilstand som dirigerer etter `NatType`: for koniske NAT-ar held han oversikt over endepunkt-uavhengige kartleggingar, medan han for symmetriske NAT-ar tildeler portar ut frå mål-tuplar. Han implementerer dessutan endepunkt-uavhengig, adresseavhengig og portavhengig inngåande filtrering. `with_port_range` kan snevre inn eller utvide portrommet for kartleggingar, noko som kan brukast til å skape hardt symmetriske scenario.

### Styring av økter

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: fører innsending, mottak og timar for eit øktepar framover.
- `drive_flow_li(world, flow_li, step)`: fører fleire `SimFlow`-grupper framover samstundes, slik at dei deler same bottleneck-node.
- `run_pair(world, future_a, future_b, max_sim_dur)`: avrundar to futures parallelt over den virtuelle tida, noko som eignar seg for asynkron prosessar som hole punching.

### Hole punching og relaying

`world.host(node_id)` returnerer ein `SimPunchHost` som implementerer `mpath_punch::PunchHost`, slik at reelle strategiar for hole punching kan køyrast på simulerte nodar. `SimControlPair::new(world, ep_a, ep_b, one_way)` opprettar eit par kontrollkanalar med propageringsforsinking og implementerer både `ControlChannel` og `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` legg til eit 4-byte `ChannelData`-hovud på kvar lenkje og bruker kanalar til å multipleksa relaying-trafikk; `RelayQueue::push_drop_oldest` og `PushOutcome` tilbyr ei avgrensa kø og ein droppestrategi, medan `ChannelDataHdr` handterer kodning og dekoding av hovuda.

### Pakkfangst og spor

`PcapWriter` kan skrive ut i libpcap-format, slik at ein kan undersøkje dataa med Wireshark; `SimPacketTrace` registrerer node, pakketype, sekvensnummer og lengd for kvar sendt pakke, noko som kan brukast til å verifisere overhead og FEC-andel.

### Relaterte crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): sans-I/O-sesjonen som blir testa.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksjonar for lenkjer og bufrer.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): definisjonar av NAT-typar.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): køyrer NAT-penetreringsstrategiar på ein simulert vert.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): implementasjon av den same sesjonen i ein verkeleg køyrar.
