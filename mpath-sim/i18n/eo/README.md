# Determinisma reto kaj NAT-simulilo

`mpath-sim` ebligas al plurvoja protokolo funkcii tute en memoro: virtuala horloĝo antaŭenigas diskretajn eventojn, 9-stata NAT-pordego decidas pri mapado kaj filtrado, ligoj laŭ agordo aldonas prokraston, perdon de paketoj kaj rapidlimon; la sama kodo povas en milisekundoj fini scenaron de WAN daŭrantan minutojn, kaj la rezultoj estas reproducteblaj.

Ĝi ne ligiĝas al realaj retkartoj nek dependas de asinkrona rultempo; per `SimWorld` ĝi eksponas nodojn, soketojn, ligojn kaj traperfajn gastojn, kiujn unuopaj testoj kaj regresiaj kazoj povas rekte regi.

## Uzo kaj interfacoj

```rust
//! Ekzemplo: kompletigi manŝakon kaj transsendi unu fluan datumserion en determinisma virtuala reto.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fiksa semo igas perdon de paketoj, ŝanceliĝon kaj tempigon tute reproducteblaj.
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

  // Ligu virtualan soketon kaj akiru la publikan adreson de la servilo.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Antaŭenigu 2 ms da virtuala tempo ĉiufoje, ĝis ambaŭ flankoj kompletigos la manŝakon.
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

  // Sendu unu fluan datumserion kaj legu ĝin ĉe la kontraŭa flanko; fine finu per FIN.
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
  println!("Virtuala tempo {:?} ricevitis {} bajtoj", world.elapsed(), got.len());
  Ok(())
}
```

La kompleta kodo troviĝas ĉe [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` kreas kloneblan mondmanĝilon; sama semo kaj sama operacia sekvenco produktas samajn rezultojn.

- `add_node` / `add_node_with_nat`: aldonu nodon kaj ĝian NAT-agadon; redonu la nodan identigilon.
- `bind_socket` / `bind_socket_with_mtu`: ligu virtualan UDP- aŭ TCP-soketon al nodo.
- `node_pub_addr`: akiru la publikan adreson de nodo post NAT-mapado.
- `set_node_profile` / `set_socket_profile`: anstataŭigu la parametrojn de ligo.
- `set_blackout` / `set_socket_blackout`: simulu interrompon de ligo.
- `rebind_nat`: igu nodon ŝanĝi sian publikan IP-adreson, por kovri scenarojn de vagado.
- `node_stat`: legu la kumulajn nombrojn de senditaj kaj ricevitaj datumoj, perditaj paketoj kaj ECN-markoj.
- `now` / `elapsed` / `advance_by` / `step`: antaŭenigu la virtualan tempon.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: kaptu paketojn kaj spuru la kapon de ĉiu paketo.

### `LinkProfile`

Priskribu la fizikajn kaj operatorajn ecojn de unudirekta ligo; la defaŭlta valoro estas pura ligo kun 20 ms da prokrasto:

- `prop_delay`, `jitter`: disiga prokrasto kaj unuforma ŝanceliĝo.
- `bw_bps`, `queue_byte_cap`: la perkapacito de DropTail-angulo kaj la maksimuma grandeco de vico.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: unurapida aŭ du-rapida ŝtonkovo, kiu povas forĵeti paketojn aŭ marki ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: sendependa perdo de paketoj kaj subitaj perdoj laŭ Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: misordigo kaj pintoj de prokrasto kun peza vosto.
- `ack_compress_span`: kunigu malgrandajn ACK-signalojn.
- `blackout`, `block_udp`, `mtu`: interrompu la ligon, bloku nur UDP, aŭ simulu nigran truon de voja MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: aktiva vico-administrado per CoDel.
- `tcp_rto`: la atendotempo por retranssendo post perdo de segmento per fidinda TCP-portanto.

`SimLinkStat` resumas, por ĉiu direkto, la nombron de senditaj kaj ricevitaj bajtoj kaj paketoj, kiel ankaŭ la kialojn de perdo — hazarda, vica, ŝtonkova, NAT-a, MTU-a, CoDel-a aŭ nigra truo — kaj ECN-markojn kaj TCP-retranssendajn nombrojn.

### `SimNat`

`SimNat` estas realstata pordegilo, kiu rutigas laŭ `NatType`: por konusa NAT ĝi konservas mapadojn sendependajn de finpunktoj; por simetria NAT ĝi asignas havenojn laŭ la celo-kvinteto, kaj implementas respektive sendependan, adres-dependan kaj haven-dependan enirfiltradon. `with_port_range` povas mallarĝigi aŭ larĝigi la spacon de mapitaj havenoj, por krei scenarojn kun rigida simetrio.

### Regado de sesioj

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: antaŭenigu la sendadon, ricevadon kaj tempigilojn de sesia paro.
- `drive_flow_li(world, flow_li, step)`: antaŭenigu samtempe plurajn `SimFlow`-grupojn, kiuj dividas la saman angulan nodon.
- `run_pair(world, future_a, future_b, max_sim_dur)`: samtempe sondu du future-ojn en virtuala tempo; taŭge por asinkronaj procedoj kiel traperfado.

### Traperfado kaj relajloj

`world.host(node_id)` redonas `SimPunchHost`, kiu efektivigas `mpath_punch::PunchHost` kaj ebligas al realaj traperfa strategioj funkcii sur simulitaj nodoj. `SimControlPair::new(world, ep_a, ep_b, one_way)` generas paron de kontrolkanaloj kun disiga prokrasto, kaj efektivigas samtempe `ControlChannel` kaj `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` aldonas 4-bajtan `ChannelData`-kapon al ajna ligo kaj per kanaloj plurigas relajan trafikon; `RelayQueue::push_drop_oldest` kaj `PushOutcome` disponigas limigitan vicon kaj politikon pri forĵetado, dum `ChannelDataHdr` respondecas pri kodado kaj malkodado de la kapo.

### Paketkaptado kaj spurado

`PcapWriter` povas skribi dosierojn en formato libpcap, por ke ili estu kontrolataj per Wireshark; `SimPacketTrace` registras la nodon, tipon, numeron kaj longon de ĉiu sendita paketo, por aserti la kromkostojn kaj la proporcion de FEC.

### Rilataj crate-oj

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：La testata sans-I/O-sesio.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：La ligaj kaj buferaj abstraktoj.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT-tipaj difinoj.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Ruli la traboran strategion sur emulita gastiganto.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：La realigo de la sama sesio sur vera funkciiga medio.
