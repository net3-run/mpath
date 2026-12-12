# Rețea deterministă și simulator NAT

`mpath-sim` permite rularea protocoalelor multipath în memorie pură: un ceas virtual avansează evenimente discrete, o poartă NAT cu 9 stări determină mapările și filtrarea, iar legăturile aplică întârzieri, pierderi de pachete și limitări de viteză conform configurației. Același cod poate rula în milisecunde scenarii WAN de minute, cu rezultate reproductibile.

Nu se leagă de plăci de rețea reale și nici nu depinde de un mediu de rulare asincron. Prin `SimWorld` expune noduri, socket-uri, legături și gazde pentru hole punching, permițând testelor unitare și cazurilor de regresie să le controleze direct.

## Utilizare și interfețe

```rust
//! Demonstrează finalizarea handshake-ului și transmiterea unui flux într-o rețea virtuală deterministă.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // O sămânță fixă face ca pierderile de pachete, jitter-ul și sincronizarea să fie complet reproductibile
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

  // Leagă un socket virtual și obține adresa publică a serverului
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Avansează timpul virtual cu 2 ms de fiecare dată, până când ambele părți finalizează handshake-ul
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

  // Trimite un flux și îl citește la celălalt capăt, încheind în final cu FIN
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
  println!("Timp virtual {:?} s-au primit {} octeți", world.elapsed(), got.len());
  Ok(())
}
```

Codul complet se găsește la [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` creează un handle de lume care poate fi clonat; aceeași sămânță și aceeași secvență de operații produc același rezultat.

- `add_node` / `add_node_with_nat`: adaugă un nod și comportamentul NAT, returnând ID-ul nodului.
- `bind_socket` / `bind_socket_with_mtu`: leagă un socket UDP sau TCP virtual pe un nod.
- `node_pub_addr`: obține adresa publică a unui nod după maparea NAT.
- `set_node_profile` / `set_socket_profile`: înlocuiește parametrii legăturii.
- `set_blackout` / `set_socket_blackout`: simulează o întrerupere a legăturii.
- `rebind_nat`: face ca nodul să schimbe adresa IP publică, acoperind scenarii de roaming.
- `node_stat`: citește numărătorile cumulative de transmis/recepționat, pierderi de pachete și ECN.
- `now` / `elapsed` / `advance_by` / `step`: avansează timpul virtual.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: capturare de pachete și urmărire a antetului pe fiecare pachet.

### `LinkProfile`

Descrie caracteristicile fizice și de operator ale unei legături unidirecționale; valorile implicite reprezintă o legătură curată de 20 ms:

- `prop_delay`, `jitter`: întârzierea de propagare și jitter-ul uniform.
- `bw_bps`, `queue_byte_cap`: lățimea de bandă a gâtului de sticlă DropTail și limita cozii.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: coș cu jetoane cu o sau două rate, care poate arunca pachete sau marca ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: pierderi de pachete independente și pierderi în rafale Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: reordonare și vârfuri de întârziere cu coadă grea.
- `ack_compress_span`: combină ACK-urile mici.
- `blackout`, `block_udp`, `mtu`: întreruperea legăturii, blocarea doar a UDP-ului și găura neagră de MTU pe rută.
- `codel_target`, `codel_interval`, `codel_ecn`: gestionare activă a cozii CoDel.
- `tcp_rto`: timpul de așteptare pentru retransmitere după pierderea unui segment pe un canal TCP de încredere.

`SimLinkStat` rezumă numărul de octeți/pachete transmise/recepționate pe fiecare direcție, precum și cauzele pierderilor de pachete (aleatorii, de coadă, de coș cu jetoane, NAT, MTU, CoDel, găură neagră), marcajele ECN și numărul de retransmiteri TCP.

### `SimNat`

`SimNat` este o poartă cu stare reală care rutază conform `NatType`: pentru NAT-ul conic menține mapări independente de endpoint, pentru NAT-ul simetric alocă porturi pe baza tuplului de destinație și implementează filtrarea de intrare independentă de endpoint, legată de adresă sau legată de port. `with_port_range` poate restrânge sau lărgi spațiul de porturi mapate, pentru a crea scenarii cu simetrie strictă.

### Conducerea sesiunilor

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: avansează transmiterea, recepția și temporizatorii unei perechi de sesiuni.
- `drive_flow_li(world, flow_li, step)`: avansează simultan mai multe seturi de `SimFlow` care partajează același nod de gât de sticlă.
- `run_pair(world, future_a, future_b, max_sim_dur)`: interoghează concurent două future pe timpul virtual, potrivit pentru procese asincrone precum hole punching.

### Hole punching și relee

`world.host(node_id)` returnează un `SimPunchHost`, care implementează `mpath_punch::PunchHost` și permite rularea strategiilor reale de hole punching pe noduri simulate. `SimControlPair::new(world, ep_a, ep_b, one_way)` generează o pereche de canale de control cu întârziere de propagare, implementând atât `ControlChannel`, cât și `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` adaugă un antet de 4 octeți `ChannelData` oricărei legături, multiplează traficul de releu pe baza canalului; `RelayQueue::push_drop_oldest` și `PushOutcome` oferă o coadă cu limită și o strategie de aruncare, iar `ChannelDataHdr` se ocupă de codificarea/decodificarea antetului.

### Capturare de pachete și urmărire

`PcapWriter` poate scrie în format libpcap, facilitând verificarea cu Wireshark; `SimPacketTrace` înregistrează nodul, tipul pachetului, numărul de secvență și lungimea fiecărui pachet trimis, pentru a verifica overhead-ul și proporția FEC.

### Crate-uri conexe

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sesiunea sans-I/O testată.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstracții pentru legături și buffer-e.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definiții de tip NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Executarea strategiei de punch-through pe gazda simulată.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementarea aceleiași sesiuni pe un runtime real.
