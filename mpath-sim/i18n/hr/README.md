# Deterministička mreža i NAT simulator

`mpath-sim` omogućuje pokretanje protokola s više putanja isključivo u memoriji: virtualni sat pokreće diskretne događaje, NAT gateway s 9 stanja određuje preslikavanja i filtriranje, a veze prema konfiguraciji primjenjuju kašnjenje, gubitak paketa i ograničenje brzine; isti kod može u milisekundama odraditi WAN scenarij od nekoliko minuta, uz ponovljive rezultate.

Nije vezan uz stvarnu mrežnu karticu niti ovisi o asinkronom izvršnom okruženju; kroz `SimWorld` izlaže čvorove, sockete, veze i hostove za probijanje NAT-a, koje unit testovi i regresijski slučajevi mogu izravno pokretati.

## Korištenje i sučelja

```rust
//! Demonstrira dovršavanje rukovanja i prijenos jednog toka u determinističkoj virtualnoj mreži.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fiksni seed čini gubitak paketa, jitter i vremenski slijed potpuno ponovljivima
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

  // Veži virtualni socket i dohvati javnu adresu poslužitelja
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Svaki put pomakni virtualno vrijeme za 2 ms dok obje strane ne dovrše rukovanje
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

  // Pošalji jedan tok i pročitaj ga na suprotnoj strani, zatim završi s FIN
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
  println!("Virtualno vrijeme {:?} primljeno {} bajtova", world.elapsed(), got.len());
  Ok(())
}
```

Cjeloviti kod nalazi se u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` stvara handle svijeta koji se može klonirati; isti seed i slijed operacija daju iste rezultate.

- `add_node` / `add_node_with_nat`: dodaje čvor i ponašanje NAT-a te vraća ID čvora.
- `bind_socket` / `bind_socket_with_mtu`: na čvoru veže virtualni UDP ili TCP socket.
- `node_pub_addr`: dohvaća javnu adresu čvora nakon NAT preslikavanja.
- `set_node_profile` / `set_socket_profile`: zamjenjuje parametre veze.
- `set_blackout` / `set_socket_blackout`: simulira prekid veze.
- `rebind_nat`: mijenja javnu IP adresu čvora i pokriva scenarij roaminga.
- `node_stat`: čita kumulativne brojače primljenog/poslanog, gubitaka paketa i ECN-a.
- `now` / `elapsed` / `advance_by` / `step`: pomiče virtualno vrijeme.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: hvatanje paketa i praćenje zaglavlja po paketu.

### `LinkProfile`

Opisuje fizičke i operaterske značajke jednosmjerne veze; zadane vrijednosti odgovaraju čistoj vezi od 20 ms:

- `prop_delay`, `jitter`: kašnjenje propagacije i ravnomjerni jitter.
- `bw_bps`, `queue_byte_cap`: propusnost DropTail uskog grla i gornja granica reda.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: jednobrzinski ili dvobrzinski token bucket, može odbacivati pakete ili postavljati ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: neovisni gubitak paketa i Gilbert-Elliottov burstni gubitak paketa.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: neuređenje i vrhovi kašnjenja s teškim repom.
- `ack_compress_span`: spajanje malih ACK-ova.
- `blackout`, `block_udp`, `mtu`: prekid veze, blokiranje samo UDP-a, crna rupa putne MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel aktivno upravljanje redom.
- `tcp_rto`: čekanje na ponovni prijenos nakon gubitka segmenta pouzdanog TCP nositelja.

`SimLinkStat` sažima broj primljenih/poslanih bajtova/paketa po smjeru, uz uzroke gubitka paketa kao što su slučajni, redni, token bucket, NAT, MTU, CoDel i blackout, te ECN oznake i brojač TCP ponovnih prijenosa.

### `SimNat`

`SimNat` je stvarni stateful gateway koji usmjerava prema `NatType`: za konusni NAT održava preslikavanja neovisna o krajnjoj točki, za simetrični NAT dodjeljuje portove prema odredišnom tupleu i zasebno implementira ulazno filtriranje neovisno o krajnjoj točki, ovisno o adresi i ovisno o portu. `with_port_range` može suziti ili proširiti prostor portova preslikavanja, za stvaranje scenarija tvrdog simetričnog NAT-a.

### Pokretanje sesija

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: napreduje prijenos i timere jednog para sesija.
- `drive_flow_li(world, flow_li, step)`: istodobno napreduje više skupova `SimFlow` koji dijele isti čvor uskog grla.
- `run_pair(world, future_a, future_b, max_sim_dur)`: istodobno ispituje dva futurea u virtualnom vremenu, prikladno za asinkrone postupke poput probijanja NAT-a.

### Probijanje NAT-a i relay

`world.host(node_id)` vraća `SimPunchHost`, implementira `mpath_punch::PunchHost`, omogućuje stvarnim strategijama probijanja NAT-a da rade na simuliranim čvorovima. `SimControlPair::new(world, ep_a, ep_b, one_way)` stvara par kontrolnih kanala s kašnjenjem propagacije, istodobno implementirajući `ControlChannel` i `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` dodaje 4-bajtno zaglavlje `ChannelData` na bilo koju vezu i multipleksira relay promet po kanalu; `RelayQueue::push_drop_oldest` i `PushOutcome` pružaju ograničeni red i politiku odbacivanja, a `ChannelDataHdr` zadužen je za kodiranje i dekodiranje zaglavlja.

### Hvatanje paketa i praćenje

`PcapWriter` može zapisati libpcap format, prikladno za pregled u Wiresharku; `SimPacketTrace` bilježi čvor, vrstu paketa, redni broj i duljinu svake poslane poruke, za provjeru troška i omjera FEC-a.

### Povezani crateovi

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): sans-I/O sesija koja se testira.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): apstrakcije veze i međuspremnika.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): definicije NAT tipova.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): izvršavanje strategije probijanja tunela na simuliranom domaćinu.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): implementacija iste sesije u stvarnom pokretanju.
