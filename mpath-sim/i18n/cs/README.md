# Deterministická síť a simulátor NAT

`mpath-sim` umožňuje spouštět protokoly s více cestami čistě v paměti: virtuální hodiny posouvají diskrétní události, 9stavová NAT brána určuje mapování a filtrování a spoje podle konfigurace zavádějí zpoždění, ztráty paketů a omezení rychlosti. Tentýž kód tak dokáže během milisekund simulovat scénáře WAN trvající minuty a výsledky jsou reprodukovatelné.

Neváže se na skutečné síťové rozhraní ani nezávisí na asynchronním běhovém prostředí. Prostřednictvím `SimWorld` poskytuje uzly, sokety, spoje a hostitele pro průraz NAT, které mohou přímo řídit unit testy a regresní případy.

## Použití a rozhraní

```rust
//! Ukázka dokončení handshake a přenosu jednoho toku v deterministické virtuální síti.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Pevný seed činí ztráty, jitter a časování plně reprodukovatelnými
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

  // Naváže virtuální socket a získá veřejnou adresu serveru
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Posouvá virtuální čas o 2 ms, dokud obě strany nedokončí handshake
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

  // Odešle jeden tok a přečte jej na protější straně, nakonec ukončí pomocí FIN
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
  println!("Virtuální čas {:?}: přijato {} bajtů", world.elapsed(), got.len());
  Ok(())
}
```

Úplný kód naleznete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` vytvoří klonovatelný handle světa; stejný seed a posloupnost operací dávají stejné výsledky.

- `add_node` / `add_node_with_nat`: přidá uzel a chování NAT, vrátí ID uzlu.
- `bind_socket` / `bind_socket_with_mtu`: naváže na uzlu virtuální UDP nebo TCP socket.
- `node_pub_addr`: získá veřejnou adresu uzlu po mapování NAT.
- `set_node_profile` / `set_socket_profile`: nahradí parametry spoje.
- `set_blackout` / `set_socket_blackout`: simuluje přerušení spoje.
- `rebind_nat`: umožní uzlu změnit veřejnou IP adresu, což pokrývá scénáře roamingu.
- `node_stat`: načte kumulativní počty odeslaných/přijatých dat, ztrát a ECN.
- `now` / `elapsed` / `advance_by` / `step`: posouvají virtuální čas.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: zachytávání paketů a trasování hlaviček po jednotlivých paketech.

### `LinkProfile`

Popisuje fyzické a provozní charakteristiky jednosměrného spoje; výchozí hodnoty odpovídají čistému spoji se zpožděním 20 ms:

- `prop_delay`, `jitter`: propagační zpoždění a rovnoměrný jitter.
- `bw_bps`, `queue_byte_cap`: šířka pásma úzkého hrdla DropTail a maximální velikost fronty.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: jednorychlostní nebo dvourychlostní token bucket, který může zahazovat pakety nebo označovat ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: nezávislé ztráty paketů a nárazové ztráty Gilbert–Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: přeuspořádání a špičky zpoždění s těžkým ocasem.
- `ack_compress_span`: slučování malých ACK.
- `blackout`, `block_udp`, `mtu`: přerušení spoje, blokování pouze UDP, černá díra MTU cesty.
- `codel_target`, `codel_interval`, `codel_ecn`: aktivní správa fronty CoDel.
- `tcp_rto`: čekací doba retransmise po ztrátě segmentu spolehlivého TCP nosiče.

`SimLinkStat` shrnuje počty bajtů/paketů odeslaných a přijatých v každém směru a také důvody ztrát, jako jsou náhodné ztráty, fronta, token bucket, NAT, MTU, CoDel a blackout, spolu se značkami ECN a počtem TCP retransmisí.

### `SimNat`

`SimNat` je skutečná stavová brána směrující podle `NatType`: pro kuželový NAT udržuje mapování nezávislé na koncovém bodě, pro symetrický NAT přiřazuje porty podle cílové n-tice a zvlášť implementuje příchozí filtrování nezávislé na koncovém bodě, závislé na adrese a závislé na portu. `with_port_range` může zúžit nebo rozšířit prostor mapovaných portů pro vytváření scénářů s přísnou symetrií.

### Řízení relací

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: posouvá odesílání, příjem a časovače páru relací.
- `drive_flow_li(world, flow_li, step)`: současně posouvá více sad `SimFlow`, které sdílejí stejný uzel úzkého hrdla.
- `run_pair(world, future_a, future_b, max_sim_dur)`: souběžně polluje dva future ve virtuálním čase, vhodné pro asynchronní postupy, jako je průraz NAT.

### Průraz NAT a relé

`world.host(node_id)` vrací `SimPunchHost`, který implementuje `mpath_punch::PunchHost`, takže skutečné strategie průrazu NAT lze spouštět na simulovaných uzlech. `SimControlPair::new(world, ep_a, ep_b, one_way)` vytváří dvojici řídicích kanálů s propagačním zpožděním a zároveň implementuje `ControlChannel` i `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` přidá na libovolný spoj 4bajtovou hlavičku `ChannelData` a multipleksuje relayovaný provoz podle kanálu; `RelayQueue::push_drop_oldest` a `PushOutcome` poskytují frontu s omezenou kapacitou a politiku zahazování, `ChannelDataHdr` zajišťuje kódování a dekódování hlaviček.

### Zachytávání paketů a trasování

`PcapWriter` umí zapisovat formát libpcap, což usnadňuje kontrolu pomocí Wiresharku; `SimPacketTrace` zaznamenává uzel, typ paketu, pořadové číslo a délku každého odeslaného paketu pro ověřování režie a poměru FEC.

### Související crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Testovaná relace sans-I/O.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstrakce propojení a vyrovnávacích pamětí.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definice typů NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Spouštění strategie procházení NAT na simulovaném hostiteli.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementace stejné relace ve skutečném běhovém prostředí.
