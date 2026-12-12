# Emulador de xarxa determinista i NAT

`mpath-sim` permet executar protocols multipath en memòria pura: un rellotge virtual avança els esdeveniments discrets, una passarel·la NAT de 9 estats decideix les traduccions i els filtres, i els enllaços apliquen retards, pèrdues de paquets i limitacions de velocitat segons la configuració. El mateix codi pot completar en mil·lisegons escenaris WAN de minuts amb resultats reproduïbles.

No es vincula a cap targeta de xarxa real ni depèn d'un runtime asíncron; mitjançant `SimWorld` exposa nodes, sòcols, enllaços i amfitrions de perforació perquè les proves unitàries i els casos de regressió els puguin controlar directament.

## Ús i interfícies

```rust
//! Demostra com completar un tres vegades de mà i transmetre un flux en una xarxa virtual determinista.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Una llavor fixa fa que les pèrdues, la variabilitat i la seqüència temporal siguin completament reproduïbles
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

  // Vincula un sòcol virtual i obté l'adreça pública del costat servidor
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Avança 2 ms de temps virtual cada vegada fins que ambdues parts completen el tres vegades de mà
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

  // Envia un flux i el llegeix al cap contrari; finalment, el tanca amb FIN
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
  println!("Temps virtual {:?} s'han rebut {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

El codi complet es troba a [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` crea un manejador de món clonable; la mateixa llavor i seqüència d'operacions produeixen el mateix resultat.

- `add_node` / `add_node_with_nat`: afegeix un node i el comportament NAT, i retorna l'ID del node.
- `bind_socket` / `bind_socket_with_mtu`: vincula un sòcol UDP o TCP virtual al node.
- `node_pub_addr`: obté l'adreça pública del node després del mapeig NAT.
- `set_node_profile` / `set_socket_profile`: substitueix els paràmetres d'enllaç.
- `set_blackout` / `set_socket_blackout`: simula una interrupció d'enllaç.
- `rebind_nat`: fa que el node canviï l'adreça IP pública, cobrint escenaris de roaming.
- `node_stat`: llegeix els recomptes acumulats d'enviats i rebuts, pèrdues de paquets i ECN.
- `now` / `elapsed` / `advance_by` / `step`: avança el temps virtual.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: captura de paquets i traça de capçaleres paquet a paquet.

### `LinkProfile`

Descriu les característiques físiques i de l'operador d'un enllaç unidireccional; els valors per defecte corresponen a un enllaç net de 20 ms:

- `prop_delay`, `jitter`: retard de propagació i fluctuació uniforme.
- `bw_bps`, `queue_byte_cap`: amplada de banda del coll d'ampolla DropTail i límit de la cua.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: galleda de fitxes d'una o dues velocitats, que pot descartar paquets o marcar-los amb ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: pèrdua independent i pèrdua en ràfegues del model Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: reordenació i pics de retard de cua pesada.
- `ack_compress_span`: combina ACK petits.
- `blackout`, `block_udp`, `mtu`: interrupció d'enllaç, bloqueig només d'UDP i pou negre de MTU de ruta.
- `codel_target`, `codel_interval`, `codel_ecn`: gestió activa de cues CoDel.
- `tcp_rto`: temps d'espera per a la retransmissió després de perdre un segment en un transport TCP fiable.

`SimLinkStat` resumeix els bytes i paquets enviats i rebuts per direcció, així com les causes de pèrdua (aleatòries, de cua, de galleda de fitxes, NAT, MTU, CoDel, pou negre, etc.), les marques ECN i els recomptes de retransmissió TCP.

### `SimNat`

`SimNat` és una passarel·la amb estat real que encamina segons `NatType`: manté mapeigs independents dels punts finals per a NAT cònic, assigna ports segons la tupla de destí per a NAT simètrica, i implementa respectivament filtratge d'entrada independent dels punts finals, relacionat amb l'adreça i relacionat amb el port. `with_port_range` permet reduir o ampliar l'espai de ports de mapeig per crear escenaris de simetria estricta.

### Impuls de sessions

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: avança l'enviament, la recepció i els temporitzadors d'un parell de sessions.
- `drive_flow_li(world, flow_li, step)`: avança simultàniament diversos grups de `SimFlow` que comparteixen el mateix node de coll d'ampolla.
- `run_pair(world, future_a, future_b, max_sim_dur)`: interroga concurrentment dos future dins del temps virtual; adequat per a fluxos asíncrons com el buidatge de ports.

### Buidatge de ports i retransmissió

`world.host(node_id)` retorna un `SimPunchHost` que implementa `mpath_punch::PunchHost`, de manera que les estratègies reals de buidatge de ports es puguin executar sobre nodes simulats. `SimControlPair::new(world, ep_a, ep_b, one_way)` genera un parell de canals de control amb retard de propagació i implementa alhora `ControlChannel` i `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` afegeix una capçalera de 4 bytes `ChannelData` a qualsevol enllaç i multiplexa el trànsit de retransmissió per canal; `RelayQueue::push_drop_oldest` i `PushOutcome` proporcionen una cua de mida limitada i una política de descarte, mentre que `ChannelDataHdr` s'encarrega de la codificació i descodificació de la capçalera.

### Captura de paquets i traçat

`PcapWriter` pot escriure en format libpcap, cosa que facilita la inspecció amb Wireshark; `SimPacketTrace` registra el node, el tipus de paquet, el número de seqüència i la longitud de cada paquet enviat, per verificar la sobrecàrrega i la proporció de FEC.

### Crate relacionats

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sessió sans-I/O sota prova.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstracció d'enllaç i búfer.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definicions de tipus NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Execució de l'estratègia de perforació en un host simulat.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementació de la mateixa sessió en un runtime real.
