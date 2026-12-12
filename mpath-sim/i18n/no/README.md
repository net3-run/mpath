# Deterministisk nettverks- og NAT-emulator

`mpath-sim` lar flerbaneprotokoller kjøre i rent minne: en virtuell klokke driver diskrete hendelser fremover, en NAT-gateway med ni tilstander avgjør kartlegging og filtrering, og koblingene pålegger forsinkelse, pakketap og hastighetsbegrensning i henhold til konfigurasjonen. Samme kode kan fullføre minutterslange WAN-scenarier på millisekunder med repeterbare resultater.

Den er ikke knyttet til fysiske nettverkskort og er heller ikke avhengig av asynkront kjøringsmiljø. Gjennom `SimWorld` eksponeres noder, sokler, koblinger og vert for NAT-gjennomstikking, slik at enhetstester og regresjonstester kan styres direkte.

## Bruk og grensesnitt

```rust
//! Demonstrerer hvordan man fullfører et håndtrykk og overfører en strøm i et deterministisk virtuelt nettverk.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Et fast frø gjør pakketap, jitter og tidslinje fullstendig repeterbare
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

  // Knytt en virtuell sokkel og hent tjenestepartnerens offentlige adresse
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Flytt den virtuelle tiden 2 ms frem hver gang, til begge parter har fullført håndtrykket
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

  // Send en strøm, les den på motparten, og avslutt til slutt med FIN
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

Se fullstendig kode i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` oppretter et klonbart verdenshåndtak. Samme frø og operasjonsrekkefølge gir samme resultat.

- `add_node` / `add_node_with_nat`: legger til en node med NAT-atferd og returnerer node-ID-en.
- `bind_socket` / `bind_socket_with_mtu`: knyter en virtuell UDP- eller TCP-sokkel til en node.
- `node_pub_addr`: henter nodeens offentlige adresse etter NAT-kartlegging.
- `set_node_profile` / `set_socket_profile`: erstatter koblingsparametre.
- `set_blackout` / `set_socket_blackout`: simulerer koblingsbrudd.
- `rebind_nat`: lar noden skifte offentlig IP-adresse for å dekke roaming-scenarier.
- `node_stat`: leser kumulativt antall sendte og mottatte pakker, pakketap og ECN-tellinger.
- `now` / `elapsed` / `advance_by` / `step`: flytter den virtuelle tiden fremover.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: pakkefangst og spor av hver pakkeoverskrift.

### `LinkProfile`

Beskriver de fysiske egenskapene og operatøregenskapene til en enkelrettet kobling. Standardverdiene representerer en ren kobling med 20 ms forsinkelse:

- `prop_delay`, `jitter`: forplantningsforsinkelse og jevn jitter.
- `bw_bps`, `queue_byte_cap`: DropTail-begrensende båndbredde og maksimal køstørrelse.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: enkelt- eller tohastighets tokenbøtte som kan kaste pakker eller merke dem med ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: uavhengig pakketap samt Gilbert-Elliott-basert burst-pakketap.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: omrekkefølging samt forsinkelsestopper med tung hale.
- `ack_compress_span`: slår sammen små ACK-er.
- `blackout`, `block_udp`, `mtu`: koblingsbrudd, blokkering av bare UDP samt stiens MTU-svart hull.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel for aktiv køhåndtering.
- `tcp_rto`: ventetid før gjen sending etter tapte segmenter over pålitelig TCP-transport.

`SimLinkStat` sammenfatter sendte og mottatte byte og pakker i hver retning, samt tapårsaker som tilfeldige tap, kø, tokenbøtte, NAT, MTU, CoDel og svart hull, i tillegg til ECN-merking og antall TCP-gjen sendinger.

### `SimNat`

`SimNat` er en tilstandsfull gateway som ruter i henhold til `NatType`: for koniske NAT-er opprettholder den kartlegginger som er uavhengige av endepunkter, mens symmetriske NAT-er tildeler porter basert på måltupler. Den implementerer dessuten henholdsvis endepunkt-uavhengig, adresseavhengig og porteavhengig innkommende filtrering. `with_port_range` kan snevre inn eller utvide området for kartlagte porter, for eksempel for å skape hardt symmetriske scenarier.

### Styring av økter

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: driver sending, mottak og timer for et øktepar fremover.
- `drive_flow_li(world, flow_li, step)`: driver flere `SimFlow`-grupper samtidig slik at de deler samme begrensende node.
- `run_pair(world, future_a, future_b, max_sim_dur)`: avhøyrer to futures parallelt i virtuell tid, noe som egner seg for asynkrone prosesser som NAT-gjennomstikking.

### NAT-gjennomstikking og relé

`world.host(node_id)` returnerer en `SimPunchHost` som implementerer `mpath_punch::PunchHost`, slik at reelle NAT-gjennomstikkings-strategier kan kjøres på simulerte noder. `SimControlPair::new(world, ep_a, ep_b, one_way)` oppretter et par kontrollkanaler med forplantningsforsinkelse og implementerer både `ControlChannel` og `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` legger til en 4 bytes `ChannelData`-overskrift på enhver kobling og multiplekserer relétrafikk basert på kanal; `RelayQueue::push_drop_oldest` og `PushOutcome` tilbyr en begrenset kø og en kasseringssstrategi, mens `ChannelDataHdr` håndterer kodning og dekoding av overskriften.

### Pakkefangst og spor

`PcapWriter` kan skrive ut i libpcap-format, noe som gjør det enkelt å undersøke dataene med Wireshark; `SimPacketTrace` registrerer node, pakketype, sekvensnummer og lengde for hver sendt pakke, og kan brukes til å verifisere overhead og FEC-andel.

### Relaterte crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): sans-I/O-økten som testes.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksjoner for koblinger og buffere.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-type-definisjoner.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): kjører hullslagingsstrategier på en simulert vert.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): implementasjonen av samme økt i et ekte kjøremiljø.
