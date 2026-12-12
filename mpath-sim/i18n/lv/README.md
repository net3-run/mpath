# Deterministiskā tīkla un NAT simulatora

`mpath-sim` ļauj daļceļu protokoliem darboties pilnībā atmiņā: virtuālais pulkstenis virza diskrētos notikumus, 9 stāvokļu NAT vārsts nosaka mapējumus un filtrēšanu, saites saskaņā ar konfigurāciju ievieš aizturi, zudumus un ātruma ierobežojumus, un ar vienu un to pašu kodu minūšu ilgus WAN scenārijus var pabeigt milisekundēs ar reproducējamiem rezultātiem.

Tas nav piesaistīts reālai tīkla kartei un neizmanto asinhrono izpildlaiku; izmantojot `SimWorld`, tas atklāj mezglus, ligzdas, saites un caururbšanas hostus, lai tos varētu tieši vadīt moduļu un regresijas testos.

## Izmantošana un saskarnes

```rust
//! Demonstrē, kā deterministiskā virtuālajā tīklā pabeigt roku spiedienu un pārraidīt vienu plūsmu.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fiksēta sēkla padara zudumus, svārstības un laika secību pilnībā reproducējamus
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

  // Piesaista virtuālo ligzdu un iegūst servera publisko adresi
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Ikreiz virza virtuālo laiku par 2 ms, līdz abas puses ir pabeigušas roku spiedienu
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

  // Pārraida vienu plūsmu, saņem to pretējā galā un beigu beigās noslēdz ar FIN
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
  println!("Virtuālajā laikā {:?} saņemti {} baiti", world.elapsed(), got.len());
  Ok(())
}
```

Pilnu kodu skatiet [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` izveido klonējamu pasaules rokturi; ar vienādu sēklu un darbību secību tiek iegūti vienādi rezultāti.

- `add_node` / `add_node_with_nat`: pievieno mezglu un NAT darbību, atgriežot mezgla ID.
- `bind_socket` / `bind_socket_with_mtu`: piesaista virtuālu UDP vai TCP ligzdu mezglā.
- `node_pub_addr`: iegūst mezgla publisko adresi pēc NAT mapēšanas.
- `set_node_profile` / `set_socket_profile`: aizstāj saites parametrus.
- `set_blackout` / `set_socket_blackout`: simulē saites pārtraukumu.
- `rebind_nat`: liek mezglam nomainīt publisko IP, simulējot nomādes scenārijus.
- `node_stat`: lasa kumulatīvos saņemto un pārraidīto datu, zudumu un ECN skaitītājus.
- `now` / `elapsed` / `advance_by` / `step`: virza virtuālo laiku.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: pakotņu uztveršana un pakotņu galviņu trajektorijas.

### `LinkProfile`

Apraksta vienvirziena saites fiziskās un operatora īpašības; noklusējuma vērtības atbilst tīrai 20 ms saitei:

- `prop_delay`, `jitter`: izplatīšanās aizture un vienmērīgas svārstības.
- `bw_bps`, `queue_byte_cap`: DropTail kakla vietas joslas platums un rindas maksimālais apjoms.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: viena vai divu ātrumu žetonu tvertne, kas var izmest pakotnes vai iezīmēt ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: neatkarīgi zudumi un Gilbert–Elliott uzbrukuma zudumi.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: neatbilstoša secība un smagās astes aiztures izcēlumi.
- `ack_compress_span`: apvieno mazās ACK.
- `blackout`, `block_udp`, `mtu`: saites pārtraukums, tikai UDP bloķēšana un ceļa MTU melnā cauruma režīms.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel aktīvā rindas pārvaldība.
- `tcp_rto`: atkārtotas pārraides gaidīšanas laiks pēc ticama TCP nesēja segmenta zuduma.

`SimLinkStat` apkopo katrā virzienā saņemto un pārraidīto baitu un pakotņu skaitu, kā arī zudumu cēloņus — nejaušus, rindas, žetonu tvertnes, NAT, MTU, CoDel un melno caurumu —, ECN atzīmes un TCP atkārtotas pārraides skaitu.

### `SimNat`

`SimNat` ir reāla stāvokļa vārsts, kas maršrutē saskaņā ar `NatType`: koniskajam NAT tā uztur no gala punktiem neatkarīgus mapējumus, bet simetriskajam NAT piešķir ostas atbilstoši mērķa korespondences elementiem, vienlaikus īstenojot attiecīgi no gala punktiem neatkarīgu, ar adresi saistītu un ar ostu saistītu ienākošo filtrēšanu. `with_port_range` var sašaurināt vai paplašināt mapējamo ostu diapazonu, lai radītu stingri simetriskus scenārijus.

### Sesiju vadīšana

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: virza vienas sesijas pāra saņemšanu, pārraidi un taimerus.
- `drive_flow_li(world, flow_li, step)`: vienlaikus virza vairākus `SimFlow` kopumus, kas koplieto vienu un to pašu kakla vietas mezglu.
- `run_pair(world, future_a, future_b, max_sim_dur)`: virtuālajā laikā paralēli apseko divus future, piemēram, caururbšanas un citiem asinhroniem procesiem.

### Caururbšana un relācija

`world.host(node_id)` atgriež `SimPunchHost`, kas īsteno `mpath_punch::PunchHost`, ļaujot reālajām caururbšanas stratēģijām darboties simulētajos mezglos. `SimControlPair::new(world, ep_a, ep_b, one_way)` izveido kontrolkanālu pāri ar izplatīšanās aizturi, vienlaikus īstenojot gan `ControlChannel`, gan `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` jebkurai saitei pievieno 4 baitu `ChannelData` galviņu un atbilstoši kanālam multipleksē relācijas trafiku; `RelayQueue::push_drop_oldest` un `PushOutcome` nodrošina ierobežotu rindu un izmešanas stratēģiju, bet `ChannelDataHdr` atbild par galviņas kodēšanu un dekodēšanu.

### Pakotņu uztveršana un trajektorijas

`PcapWriter` var rakstīt libpcap formātā, lai to varētu pārbaudīt ar Wireshark; `SimPacketTrace` reģistrē katra nosūtītā datagrammas mezglu, pakotnes veidu, secības numuru un garumu, lai varētu pārbaudīt izmaksas un FEC attiecību.

### Saistītie crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：pārbaudāmā sans-I/O sesija.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：saites un bufera abstrakcijas.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT veidu definīcijas.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：caururbšanas stratēģijas izpilde simulētajā saimniekā.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)： tās pašas sesijas realizācija reālajā izpildes vidē.
