# Determinisztikus hálózat- és NAT-emulátor

A `mpath-sim` memóriában futtatja a többutas protokollokat: a virtuális óra hajtja előre a diszkrét eseményeket, a 9 állapotú NAT-átjáró dönti el a leképezést és a szűrést, a kapcsolatok pedig a konfiguráció szerint alkalmaznak késleltetést, csomagvesztést és sebességkorlátozást. Ugyanaz a kód perceknyi WAN-helyzeteket futtathat le néhány millimásodperc alatt, az eredmények pedig reprodukálhatók.

Nem kötődik valós hálózati kártyához, és nem támaszkodik aszinkron futtatókörnyezetre sem. A `SimWorld` közvetlenül elérhetővé teszi a csomópontokat, a socketeket, a kapcsolatokat és a lyukütő gazdagépet, így az egység- és a regressziós tesztek közvetlenül vezérelhetik őket.

## Használat és interfészek

```rust
//! ! Bemutatja, hogyan fejeződik be a kézfogás, és hogyan továbbítható egy adatfolyam egy determinisztikus virtuális hálózatban.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Az rögzített mag miatt a csomagvesztés, az ingadozás és az időzítés teljesen reprodukálható.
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

  // Hozzárendelés egy virtuális sockethez, majd a szerver nyilvános címének lekérése.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // A virtuális idő 2 ms-os lépésekkel halad előre, amíg mindkét fél be nem fejezi a kézfogást.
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

  // Egy adatfolyam elküldése és a másik oldalon történő beolvasása, majd a FIN-jelzéses befejezés.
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
  println!("A virtuális idő {:?} pontján {} bájt érkezett", world.elapsed(), got.len());
  Ok(())
}
```

A teljes kód az [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) fájlban található.

### `SimWorld`

A `SimWorld::new(seed)` klónozható világhivatkozást hoz létre; az azonos mag és műveletsor azonos eredményt ad.

- `add_node` / `add_node_with_nat`: csomópontot, illetve NAT-viselkedést ad hozzá, és visszaadja a csomópont azonosítóját.
- `bind_socket` / `bind_socket_with_mtu`: virtuális UDP- vagy TCP-socketet rendel hozzá a csomoponthoz.
- `node_pub_addr`: lekéri a csomópont NAT-leképezés utáni nyilvános címét.
- `set_node_profile` / `set_socket_profile`: felcseréli a kapcsolati paramétereket.
- `set_blackout` / `set_socket_blackout`: hálózati kiesést szimulál.
- `rebind_nat`: a csomópont nyilvános IP-címének megváltoztatásával vándorlási helyzeteket modellez.
- `node_stat`: lekéri az összesített küldött és fogadott adatmennyiséget, a csomagvesztést, valamint az ECN-számítókat.
- `now` / `elapsed` / `advance_by` / `step`: előreviszi a virtuális időt.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: csomagfogást és csomagonkénti fejlécnyomkövetést biztosít.

### `LinkProfile`

Egy egyirányú kapcsolat fizikai és szolgáltatói jellemzőit írja le; az alapértelmezett érték egy 20 ms-es, zavarmentes kapcsolat:

- `prop_delay`, `jitter`: terjedési késleltetés és egyenletes ingadozás.
- `bw_bps`, `queue_byte_cap`: DropTail-szűk keresztmetszet sávszélessége és a sor maximális mérete.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: egyszabályos vagy kettőszabályos tokenkosár, amely csomagokat dobhat el vagy ECN-jelölést alkalmazhat.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: független csomagvesztés, valamint Gilbert-Elliott-típusú csomagvesztési rohamok.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: rendszertelen sorrend, valamint nehézfarkú késleltetési csúcsok.
- `ack_compress_span`: kis ACK-ek összevonása.
- `blackout`, `block_udp`, `mtu`: hálózati kiesés, kizárólagos UDP-blokkolás, valamint útvonal-MTU-fekete lyuk.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel aktív sorkezelés.
- `tcp_rto`: a megbízható TCP-en közvetített szakasz elvesztése utáni újraadási várakozás.

A `SimLinkStat` összesíti az egyes irányokban küldött és fogadott bájt- és csomagszámot, valamint a véletlen, sor-, tokenkosár-, NAT-, MTU- és CoDel-okozta csomagvesztések számát, az ECN-jelöléseket és a TCP-újraadási számlálókat.

### `SimNat`

A `SimNat` a `NatType` alapján irányító, valódi állapotú átjáró: a konikus NAT esetén végponthoz nem köthető leképezéseket tart nyilván, a szimmetrikus NAT esetén a célcím szerinti tuple alapján rendel portokat, és végponthoz nem köthető, címhez kötött és porthoz kötött bejövő szűrést valósít meg egyenként. A `with_port_range` szűkítheti vagy bővítheti a leképezési porttartományt, így szigorúan szimmetrikus helyzetek állíthatók elő.

### Ülések vezérlése

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: előreviszi egy ülés mindkét irányú adatátvitelét és időzítőit.
- `drive_flow_li(world, flow_li, step)`: több `SimFlow` csoportot vezet egyszerre, amelyek ugyanazt a szűk keresztmetszetű csomópontot osztják meg.
- `run_pair(world, future_a, future_b, max_sim_dur)`: párhuzamosan lekérdezi két future-t a virtuális időben; lyukütéshez és más aszinkron folyamatokhoz alkalmas.

### Lyukütés és relé

A `world.host(node_id)` egy `SimPunchHost`-ot ad vissza, amely megvalósítja a `mpath_punch::PunchHost` interfészt, így a valódi lyukütési stratégiák szimulált csomópontokon is futtathatóak. A `SimControlPair::new(world, ep_a, ep_b, one_way)` terjedési késleltetéssel rendelkező vezérlőcsatorna-párt hoz létre, amely egyszerre valósítja meg a `ControlChannel` és a `PunchSignal` interfészt.

A `RelayLink::new(inner, relay_addr, peer_addr, channel)` 4 bájtos `ChannelData` fejlécet ad bármely kapcsolathoz, és csatornánként multiplexeli a reléforgalmat; a `RelayQueue::push_drop_oldest` és a `PushOutcome` korlátozott méretű sort és eldobási stratégiát biztosít, míg a `ChannelDataHdr` a fejléc kódolását és dekódolását végzi.

### Csomagfogás és nyomkövetés

A `PcapWriter` libpcap-formátumban ír ki adatokat, így Wireshark segítségével vizsgálhatók meg; a `SimPacketTrace` rögzíti az elküldött csomagok csomópontját, csomagtípusát, sorszámát és hosszát, a túlfekvítés és az FEC-arány ellenőrzésére.

### Kapcsolódó crate-ok

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：A vizsgált sans-I/O munkamenet.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Kapcsolat- és puffer-absztrakció.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT-típusdefiníciók.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Lyukütési stratégiák futtatása szimulált gazdagépen.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Ugyanazon munkamenet megvalósítása valódi futtatókörnyezeten.
