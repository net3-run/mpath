# Sare deterministakoa eta NAT simulagailua

`mpath-sim`-ek bide anitzeko protokoloak memoria hutsean exekutatzea ahalbidetzen du: erloju birtualak gertaera diskretuak aurrera eramaten ditu, 9 egoerako NAT atebatek mapaketa eta iragazketa erabakitzen dituzte, eta loturek konfigurazioaren arabera atzerapenak, pakete-galera eta abiadura-mugak ezartzen dituzte. Kode bera erabiliz, minutuko WAN eszenatokiak milisegundotan exekuta daitezke, emaitzak errepikagarriak izanik.

Ez da sare-karta fisiko batera lotzen, ezta exekuzio asinkronoarentzako exekutzailearekin ere menpe egiten; `SimWorld` bidez nodoak, soketak, loturak eta zulo-zulaketarako ostalariak eskaintzen ditu, unitate-probetan eta regresio-testuetan zuzenean gidatzeko.

## Erabilera eta interfazeak

```rust
//! Sare birtual determinista batean eskukada bat osatzea eta fluxu bat transmititzea erakusten du.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Hazia finkoak pakete-galera, dardara eta denbora-tarteketa erabat errepikagarri bihurtzen ditu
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

  // Lotu soketa birtuala eta lortu zerbitzariaren helbide publikoa
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Aurrera egin 2 ms-ko tartean denbora birtualean, bi aldeek eskukada osatu arte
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

  // Bidali fluxu bat eta irakurri kontrako aldean; amaitu FIN seinal batekin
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
  println!("Denbora birtualean {:?}, {} byte jasota", world.elapsed(), got.len());
  Ok(())
}
```

Kode osoa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) fitxategian dago.

### `SimWorld`

`SimWorld::new(seed)`-ek munduaren klonagarria den esku-hartza bat sortzen du; hazia eta eragiketa-sekuentzia berak emaitza berak ematen ditu.

- `add_node` / `add_node_with_nat`: nodo bat eta haren NAT portaera gehitzen dituzte, nodo-ID bat itzultzen dutelarik.
- `bind_socket` / `bind_socket_with_mtu`: nodo batean UDP edo TCP soketa birtuala lotzen dute.
- `node_pub_addr`: nodoaren NAT mapaketaren ondoriozko helbide publikoa lortzen du.
- `set_node_profile` / `set_socket_profile`: loturaren parametroak ordezten dituzte.
- `set_blackout` / `set_socket_blackout`: loturaren etenak simulatzen dituzte.
- `rebind_nat`: nodoaren IP publikoa aldatzen du, mugikortasun-eszenatokiak estaltzeko.
- `node_stat`: bidalketa eta jasotze metatuak, pakete-galera eta ECN zenbaketak irakurtzen ditu.
- `now` / `elapsed` / `advance_by` / `step`: denbora birtuala aurrera eramaten dute.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: pakete-harrapeta eta pakete bakoitzaren buru-arrastoa.

### `LinkProfile`

Bide unibide baten ezaugarri fisikoak eta operatiboak deskribatzen ditu; balio lehenak 20 ms-ko bide garbi bat adierazten du:

- `prop_delay`, `jitter`: propagazio-atzerapena eta dardara uniformea.
- `bw_bps`, `queue_byte_cap`: DropTail bide-mugatzailearen banda-zabalera eta ilararen gehieneko tamaina.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: abiadura bakarreko edo biko teletxanpon-tolostoa; paketeak baztertu edo ECN markatu ditzake.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: pakete-galera independentea eta Gilbert-Elliott metodoaren galera-bultzak.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: ordena-nahaspena eta atzerapen-piko astunak.
- `ack_compress_span`: ACK txikiak konprimatu eta bateratzen ditu.
- `blackout`, `block_udp`, `mtu`: lotura-etena, UDP bakarrik blokeatzea eta bideko MTU zulo beltza.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel ilara-kudeaketa aktiboa.
- `tcp_rto`: TCP fidagarriak datu-zati bat galdu ondoren birbidaltzeko itxaronaldia.

`SimLinkStat`-ek norabide bakoitzean bidalitako eta jasotako byte eta pakete kopuruak laburbiltzen ditu; halaber, pakete-galeraren arrazoiak (ausazkoak, ilarakoak, teletxanpokoak, NAT-ekoak, MTU-koak, CoDel-ekoak eta zulo beltzekoak), ECN markak eta TCP birbidalketen kopurua.

### `SimNat`

`SimNat` `NatType`-aren arabera bideratzen duen egoera-atebate benetakoa da: NAT konikoetarako muturretatik independenteak diren mapaketak mantentzen ditu, NAT simetrikotarako helburu-tupletaren arabera portuak esleitzen ditu, eta muturretatik independenteak, helburuarekin lotutako eta portuarekin lotutako sarrerako iragazketak gauzatzen ditu. `with_port_range`-ek mapaketako portu-espazioa estutu edo zabaldu dezake, NAT oso simetrikoak sortzeko.

### Saioak gidatzea

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: saio-pare baten bidalketa, jasotzea eta temporizadoreak aurrera eramaten ditu.
- `drive_flow_li(world, flow_li, step)`: `SimFlow` talde batzuk aldi berean aurrera eramaten ditu, bide-mugatzaile berdinak partekatuz.
- `run_pair(world, future_a, future_b, max_sim_dur)`: bi future aldi berean eskaneatzen ditu denbora birtualean; egokia da zulo-zulaketa bezalako prozesu asinkronoetarako.

### Zulo-zulaketa eta errepikapena

`world.host(node_id)`-k `SimPunchHost` bat itzultzen du, `mpath_punch::PunchHost` inplementatuz; horri esker, zulo-zulaketarako estrategia benetakoak nodo simulatuetan exekuta daitezke. `SimControlPair::new(world, ep_a, ep_b, one_way)`-k propagazio-atzerapena duten kontrol-kanal pare bat sortzen du, eta `ControlChannel` zein `PunchSignal` inplementatzen ditu.

`RelayLink::new(inner, relay_addr, peer_addr, channel)`-ek 4 byteko `ChannelData` buru bat gehitzen du edozein loturari, eta kanalaren arabera bideratzen du errepikapen-trafikoa; `RelayQueue::push_drop_oldest` eta `PushOutcome` ilara mugatuak eta baztertze-estrategiak eskaintzen dituzte, eta `ChannelDataHdr`-ek buruen kodetzea eta deskodetzea kudeatzen ditu.

### Pakete-harrapetak eta arrastoa

`PcapWriter`-ek libpcap formatuan idatz dezake, Wireshark bidez aztertzeko; `SimPacketTrace`-k bidalitako mezu bakoitzaren nodoa, pakete-mota, zenbakia eta luzera erregistratzen ditu, kostu eta FEC proportzioa baieztatzeko.

### Lotutako crate-ak

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Probaketen sans-I/O saioa.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Estekaren eta buferren abstrakzioa.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT motaren definizioa.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Hostu simulatuan NAT zeharkatzeko estrategia exekutatzea.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Saio berearen implementazioa erreal-runtimean.
