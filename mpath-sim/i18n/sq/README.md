# Rrjeti i determinuar dhe simulatori NAT

`mpath-sim` lejon protokollin me shumë rrugë të funksionojë plotësisht në memorie: ora virtuale përparon ngjarjet diskrete, porta NAT me 9 gjendje përcakton pasqyrimet dhe filtrimin, ndërsa lidhjet zbatojnë vonesë, humbje paketash dhe kufizim shpejtësie sipas konfigurimit. I njëjti kod mund të përfundojë brenda milisekondave skenare WAN prej disa minutash, me rezultate të ripërsëritshme.

Nuk lidhet me asnjë kartë rrjeti reale dhe nuk varet nga një runtime asinkron. Përmes `SimWorld`, ai ekspozon nyje, socket-e, lidhje dhe host-e për hapjen e portave, duke i mundësuar testeve njësi dhe rasteve të regresit t'i drejtojnë drejtpërdrejt.

## Përdorimi dhe ndërfaqet

```rust
//! Shembull i përfundimit të dorëzimit të dorës dhe transmetimit të një fluksi në një rrjet virtual të determinuar.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Një farë e fiksuar i bën plotësisht të ripërsëritshme humbjet e paketave, luhatjen dhe kronologjinë.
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

  // Lidhni socket-in virtual dhe merrni adresën publike të serverit.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Përparoni kohën virtuale me 2 ms në çdo hap, derisa të dyja palët të përfundojnë dorëzimin e dorës.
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

  // Dërgoni një fluks dhe lexojeni në anën tjetër, pastaj përfundoni me FIN.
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
  println!("Në kohën virtuale {:?} u morën {} bajte", world.elapsed(), got.len());
  Ok(())
}
```

Kodi i plotë gjendet në [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` krijon një dorezë bote që mund të klonohet; një farë dhe një sekuencë operacionesh njësoj japin rezultate njësoj.

- `add_node` / `add_node_with_nat`: shton një nyje dhe sjelljen e saj NAT, duke kthyer ID-në e nyjës.
- `bind_socket` / `bind_socket_with_mtu`: lidh një socket virtual UDP ose TCP në një nyje.
- `node_pub_addr`: merr adresën publike të nyjës pas pasqyrimit NAT.
- `set_node_profile` / `set_socket_profile`: zëvendëson parametrat e lidhjes.
- `set_blackout` / `set_socket_blackout`: simulon ndërprerjen e lidhjes.
- `rebind_nat`: i bën nyjës të ndërrojë adresën IP publike, për të mbuluar skenare roamingu.
- `node_stat`: lexon numërimet e grumbulluara të dërgimeve dhe marrjeve, humbjeve të paketave dhe ECN.
- `now` / `elapsed` / `advance_by` / `step`: përparojnë kohën virtuale.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: kapjen e paketave dhe gjurma e kokave paketë-për-paketë.

### `LinkProfile`

Përshkruan karakteristikat fizike dhe të operatorit të një lidhjeje njëdrejtimëshe; vlerat parazgjedhuse përcaktojnë një lidhje të pastër me vonesë 20 ms:

- `prop_delay`, `jitter`: vonesa e përhapjes dhe luhatja uniforme.
- `bw_bps`, `queue_byte_cap`: shpejtësia e kanalit të ngushtë DropTail dhe kufiri i radhës.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: kovë me një ose dy shpejtësi, e cila mund të hedhë paketat ose t'u vendosë shenjën ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: humbje të pavarura paketash dhe humbje në grumbuj me modelin Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: çrenditje dhe kulme të vonesës me bisht të rëndë.
- `ack_compress_span`: bashkon ACK-të e vogla.
- `blackout`, `block_udp`, `mtu`: ndërprerje e lidhjes, bllokim vetëm i UDP-së dhe vrimë e zezë e MTU-së së rrugës.
- `codel_target`, `codel_interval`, `codel_ecn`: menaxhimi aktiv i radhës me CoDel.
- `tcp_rto`: koha e pritjes për ripërtëritjen e segmenteve të humbura të transportit TCP të besueshëm.

`SimLinkStat` përmbledh numrin e bajteve dhe paketave të dërguara e të marra në secilën drejtim, si dhe shkaqet e humbjes së paketave—rastësore, nga radha, nga kova me monedha, NAT, MTU, CoDel, vrima e zezë etj.—si dhe shenjat ECN dhe numrin e ripërtëritjeve TCP.

### `SimNat`

`SimNat` është një portë me gjendje reale që rrugëzon sipas `NatType`: për NAT konike mban pasqyrime të pavarura nga skajet, ndërsa për NAT simetrike cakton porta sipas tupës destinacioni; gjithashtu zbaton filtrimin hyrës të pavarur nga skajet, të lidhur me adresën ose të lidhur me portën. `with_port_range` mund ta ngushtojë ose zgjerojë hapësirën e portave të pasqyruara, për të krijuar skenare simetrie të fortë.

### Drejtimi i seancave

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: përparon dërgimin, marrjen dhe timerat e një çifti seancash.
- `drive_flow_li(world, flow_li, step)`: përparon njëkohësisht disa grupe `SimFlow`, të cilat ndajnë të njëjtën nyje me kanal të ngushtë.
- `run_pair(world, future_a, future_b, max_sim_dur)`: bën pyetje konkurrente ndaj dy future-ve në kohën virtuale; është e përshtatshme për procese asinkrone si hapja e portave.

### Hapja e portave dhe relaja

`world.host(node_id)` kthen një `SimPunchHost`, i cili implementon `mpath_punch::PunchHost` dhe lejon që strategjitë reale të hapjes së portave të funksionojnë mbi nyjet e simuluara. `SimControlPair::new(world, ep_a, ep_b, one_way)` krijon një çift kanale kontrolli me vonesë përhapjeje, duke implementuar njëkohësisht `ControlChannel` dhe `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` shton një kokë 4-bajtëshe `ChannelData` në çdo lidhje dhe përdor kanalet për të multipleksuar trafikin e relajtimit; `RelayQueue::push_drop_oldest` dhe `PushOutcome` ofrojnë një radhë me kufi dhe strategji hedhjeje, ndërsa `ChannelDataHdr` merret me kodimin dhe dekodimin e kokave.

### Kapja e paketave dhe gjurmimi

`PcapWriter` mund të shkruajë në formatin libpcap, duke lehtësuar kontrollin me Wireshark; `SimPacketTrace` regjistron nyjen, llojin e paketës, numrin e renditjes dhe gjatësinë e çdo mesazhi të dërguar, për të verifikuar mbivendosjen dhe raportin e FEC.

### Crate përkatëse

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sesioni sans-I/O që po testohet.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstraksionet e lidhjes dhe të tamponit.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Përkufizimet e llojeve NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Ekzekutimi i strategjisë së depërtimit në hostin e simuluar.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementimi i të njëjtit sesion në një runtime real.
