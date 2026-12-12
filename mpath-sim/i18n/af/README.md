# Deterministiese netwerk- en NAT-emuleerder

`mpath-sim` laat multipadprotokolle binne suiwer geheue loop: 'n virtuele klok vorder deur diskrete gebeurtenisse, 'n NAT-poortaal met 9 toestande bepaal toewysings en filterings, en skakels word volgens konfigurasie met vertraging, pakketverlies en bandbreedtebeperking toegerus. Dieselfde kode kan WAN-scenario's van etlike minute binne millisekondes voltooi, met herhaalbare resultate.

Dit bind nie aan werklike netwerkkaarte nie en is ook nie afhanklik van 'n asynchrone uitvoeringstyd nie. Deur `SimWorld` word nodusse, sokkete, skakels en gatboor-gashere blootgestel, sodat eenheidstoetse en regressiegevalle dit direk kan aanstuur.

## Gebruik en koppelvlakke

```rust
//! Toon hoe 'n handdruk in 'n deterministiese virtuele netwerk voltooi word en 'n stroom oorgedra word.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // 'n Vaste saad maak pakketverlies, skommelings en tydsvolgorde volledig herhaalbaar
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

  // Bind 'n virtuele sokket en verkry die bediener se openbare adres
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Vorder elke keer 2 ms virtuele tyd totdat albei kante die handdruk voltooi het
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

  // Stuur 'n stroom en lees dit aan die teenkant; sluit laastens met FIN af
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
  println!("Virtuele tyd {:?} het {} grepe ontvang", world.elapsed(), got.len());
  Ok(())
}
```

Die volledige kode is beskikbaar by [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` skep 'n kloonbare wêreldhandvatsel; dieselfde saad

- `add_node` / `add_node_with_nat`: Voeg 'n node en NAT-gedrag by en gee die node-ID terug.
- `bind_socket` / `bind_socket_with_mtu`: Bind 'n virtuele UDP- of TCP-socket op die node.
- `node_pub_addr`: Verkry die openbare IP-adres waarna die node deur NAT gekaart is.
- `set_node_profile` / `set_socket_profile`: Vervang skakelparameters.
- `set_blackout` / `set_socket_blackout`: Simuleer 'n skakelonderbreking.
- `rebind_nat`: Laat die node se openbare IP-adres verander; dek roaming-senario's.
- `node_stat`: Lees die kumulatiewe telling van oorgedra en ontvangde data, pakketverlies en ECN.
- `now` / `elapsed` / `advance_by` / `step`: Vorder die virtuele tyd vorentoe.
- `enable_pcap` / `take_pcap`、`enable_trace` / `take_trace`: Pakketvang en per-pakkethoof-opsporing.

### `LinkProfile`

Beskryf die fisiese en operatoreienskappe van 'n eenrigting-skakel; die verstekwaardes dui op 'n skoon 20 ms-skakel:

- `prop_delay`、`jitter`: Voortplantingsvertraging en eenvormige jitter.
- `bw_bps`、`queue_byte_cap`: DropTail-bottelnekbandwydte en toumaksimum.
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn`: Enkel- of dubbeltempo-tjipemmer wat pakkette kan verloor of ECN kan merk.
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm`: Onafhanklike pakketverlies en Gilbert-Elliott-pakketverliesuitbarstings.
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay`: Verkeerde volgorde en swaartekragvertragingpieke.
- `ack_compress_span`: Kombineer klein ACK's.
- `blackout`、`block_udp`、`mtu`: Skakelonderbreking, blokkering van slegs UDP en pad-MTU-swartgat.
- `codel_target`、`codel_interval`、`codel_ecn`: CoDel-aktiewe toubestuur.
- `tcp_rto`: Herseindagtyd na segmentverlies op 'n betroubare TCP-vrag.

`SimLinkStat` som die oorgedra en ontvangde bytes/pakkette per rigting op, asook pakketverliesredes (ewekansig, tou, tjipemmer, NAT, MTU, CoDel, swartgat) en ECN-merke sowel as TCP-herseindellings.

### `SimNat`

`SimNat` is 'n werklike-toestand-gateway wat volgens `NatType` roeteer: dit handhaaf eindpunt-onafhanklike kaarte vir kegelnat, ken poorte toe volgens die doel-tuple vir simmetriese nat, en implementeer onderskeidelik eindpunt-onafhanklike, adres-afhanklike en poort-afhanklike inkomende filtering. `with_port_range` kan die ruimte van gekaarte poorte verklein of verwyd om hard-simmetriese scenario's te skep.

### Stuur sessies

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Vorder die oordrag, ontvangs en tyders van 'n sessiepaar vorentoe.
- `drive_flow_li(world, flow_li, step)`: Vorder verskeie `SimFlow`-groepe gelyktydig vorentoe terwyl hulle dieselfde bottelneknode deel.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Vra twee futures gelyktydig af oor virtuele tyd; geskik vir asynchrone vloeiens soos gatboor.

### Gatboor en deurskakeling

`world.host(node_id)` gee `SimPunchHost` terug wat `mpath_punch::PunchHost` implementeer sodat werklike gatboorstrategieë op gesimuleerde nodes kan loop. `SimControlPair::new(world, ep_a, ep_b, one_way)` skep 'n paar beheerkanaale met voortplantingsvertraging wat terselfdertyd `ControlChannel` en `PunchSignal` implementeer.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` voeg 'n 4-byte `ChannelData`-kop by op enige skakel en hergebruik deurskakelverkeer per kanaal; `RelayQueue::push_drop_oldest` en `PushOutcome` verskaf 'n begrensde tou en verloorstrategie, terwyl `ChannelDataHdr` vir die kodeer en ontkodeer van kops aanteen is.

### Pakketvang en spoorlys

`PcapWriter` kan in libpcap-formaat skryf vir oorsig in Wireshark; `SimPacketTrace` registreer vir elke oorgedrade pakket die node, pakkettipe, seq-nommer en lengte, om oorkoste en FEC-verhoudings te toets.

### Verwante crate's

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Die sans-I/O-sessie wat getoets word.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Skakel- en bufferabstraksies.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT-tipeverklarings.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Voer die gate-breekstrategie op die gesimuleerde gasheer uit.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Die implementering van dieselfde sessie op 'n werklike uitvoertyd.
