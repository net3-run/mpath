# Deterministisch netwerk- en NAT-simulator

`mpath-sim` laat multipath-protocollen in puur geheugen draaien: een virtuele klok stuurt discrete gebeurtenissen aan, een 9-staps NAT-gateway bepaalt mapping en filtering, en schakels passen volgens de configuratie vertraging, pakketverlies en bandbreedtelimieten toe. Dezelfde code draait een WAN-scenario van minuten in milliseconden met reproduceerbare resultaten.

Het bindt niet aan echte netwerkkaarten en is niet afhankelijk van een asynchrone runtime; via `SimWorld` worden knooppunten, sockets, schakels en hole-punching-hosts blootgelegd, zodat eenheidstests en regressietests ze rechtstreeks kunnen aansturen.

## Gebruik en interfaces

```rust
//! Toont een handshake in een deterministisch virtueel netwerk en het verzenden van een stroom.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Een vaste seed maakt pakketverlies, jitter en timing volledig reproduceerbaar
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

  // Virtuele socket binden en het openbare IP-adres van de server ophalen
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Per stap 2 ms virtuele tijd vooruit, totdat beide partijen de handshake hebben voltooid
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

  // Een stroom verzenden en aan de overkant lezen, afsluiten met FIN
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
  println!("Virtuele tijd {:?} ontvangen {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

Zie de volledige code in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` maakt een kloonbare wereldhandler aan; dezelfde seed en eenzelfde reeks operaties produceren hetzelfde resultaat.

- `add_node` / `add_node_with_nat`: knooppunt toevoegen met NAT-gedrag, retourneert de knooppunt-ID.
- `bind_socket` / `bind_socket_with_mtu`: virtuele UDP- of TCP-socket binden op een knooppunt.
- `node_pub_addr`: het openbare adres van een knooppunt na NAT-mapping opvragen.
- `set_node_profile` / `set_socket_profile`: schakelparameters vervangen.
- `set_blackout` / `set_socket_blackout`: schakeluitval simuleren.
- `rebind_nat`: openbaar IP-adres van een knooppunt wijzigen, dekt roaming-scenario's.
- `node_stat`: cumulatieve verzend/ontvangst-, verlies- en ECN-tellingen ophalen.
- `now` / `elapsed` / `advance_by` / `step`: virtuele tijd vooruitzetten.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: pakketcapturing en per-packet-kopspoor.

### `LinkProfile`

Beschrijft de fysieke en operatorkenmerken van een eenrichtingsschakel; de standaardwaarden geven een schone schakel van 20 ms:

- `prop_delay`, `jitter`: propagatietracking en uniforme jitter.
- `bw_bps`, `queue_byte_cap`: DropTail-bottleneckbandbreedte en wachtrijlimiet.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: enkel- of dubbelratio-tokenbucket, met pakketverlies of ECN-markering.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: onafhankelijk pakketverlies en Gilbert-Elliott-burstverlies.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: pakketverwarring en zware-staart-latentiepiken.
- `ack_compress_span`: kleine ACK's samenvoegen.
- `blackout`, `block_udp`, `mtu`: schakeluitval, alleen UDP blokkeren, pad-MTU-zwart gat.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel-actieve wachtrijbeheersing.
- `tcp_rto`: hertransmissiewacht na segmentverlies op een betrouwbare TCP-drager.

`SimLinkStat` verzamelt per richting verzonden/ontvangen bytes en pakketten, alsook verliesredenen (toevallig, wachtrij, tokenbucket, NAT, MTU, CoDel, zwart gat) en ECN-markeringen en TCP-hertransmissietellingen.

### `SimNat`

`SimNat` is een statiegateway gerouteerd op `NatType`: voor conische NAT worden endpoint-onafhankelijke mappingen onderhouden, voor symmetrische NAT worden poorten per bestemmings-tupel toegewezen, en worden respectievelijk endpoint-onafhankelijke, adres-gerelateerde en poort-gerelateerde inkomende filteringen geïmplementeerd. `with_port_range` kan de mapping-poortruimte inkrimpen of uitbreiden om harde symmetrische scenario's te creëren.

### Sessies aansturen

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: verzending, ontvangst en timers van een sessiepaar vooruitzetten.
- `drive_flow_li(world, flow_li, step)`: meerdere `SimFlow`-groepen gelijktijdig vooruitzetten, met een gedeeld bottleneckknooppunt.
- `run_pair(world, future_a, future_b, max_sim_dur)`: twee futures concurrent in de virtuele tijd afhandelen, geschikt voor asynchrone processen zoals hole-punching.

### Hole-punching en relay

`world.host(node_id)` retourneert `SimPunchHost`, die `mpath_punch::PunchHost` implementeert, zodat echte hole-punching-strategieën op gesimuleerde knooppunten draaien. `SimControlPair::new(world, ep_a, ep_b, one_way)` genereert een paar controlekanalen met propagatietracking, die zowel `ControlChannel` als `PunchSignal` implementeren.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` voegt op elke schakel een 4-byte `ChannelData`-kop toe en multiplexeert relayverkeer per kanaal; `RelayQueue::push_drop_oldest` en `PushOutcome` bieden een beperkte wachtrij met discard-strategie, en `ChannelDataHdr` verzorgt de kopcodering/-decodering.

### Pakketcapturing en sporen

`PcapWriter` kan in libpcap-formaat schrijven, handig voor inspectie in Wireshark; `SimPacketTrace` registreert per verzonden pakket het knooppunt, pakkettype, seqnummer en lengte, voor verificatie van overhead en FEC-verhouding.

### Gerelateerde crates

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): de geteste sans-I/O-sessie.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): de abstractie van koppelingen en buffers.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): de definitie van NAT-types.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): het uitvoeren van de punch-strategie op een gesimuleerde host.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): de implementatie van dezelfde sessie op een echte runtime.
