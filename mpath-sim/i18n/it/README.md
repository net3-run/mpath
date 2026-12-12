# Simulatore di rete deterministica e NAT

`mpath-sim` esegue i protocolli multipath interamente in memoria: un clock virtuale avanza con eventi discreti, un gateway NAT a 9 stati decide le mappature e i filtri, e i collegamenti applicano ritardi, perdite di pacchetti e limiti di velocità secondo la configurazione. Lo stesso codice può completare in pochi millisecondi scenari WAN della durata di minuti, garantendo risultati riproducibili.

Non si lega a interfacce di rete reali né dipende da runtime asincroni. Attraverso `SimWorld` espone nodi, socket, collegamenti e host per il hole punching, consentendo a test unitari e casi di regressione di gestirli direttamente.

## Utilizzo e interfacce

```rust
//! Dimostrazione di completamento dell'handshake e trasmissione di un flusso in una rete virtuale deterministica.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Un seed fisso rende completamente riproducibili perdite, jitter e temporizzazioni.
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

  // Si associa un socket virtuale e si ottiene l'indirizzo pubblico del server.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Si avanza di 2 ms di tempo virtuale a ogni passo, fino al completamento dell'handshake da parte di entrambi.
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

  // Si invia un flusso e lo si legge sul lato opposto, terminando infine con FIN.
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
  println!("Tempo virtuale {:?} ricevuti {} byte", world.elapsed(), got.len());
  Ok(())
}
```

Il codice completo è disponibile in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` crea un handle del mondo clonabile; lo stesso seed e la stessa sequenza di operazioni producono sempre lo stesso risultato.

- `add_node` / `add_node_with_nat`: aggiunge un nodo e il relativo comportamento NAT, restituendone l'ID.
- `bind_socket` / `bind_socket_with_mtu`: associa un socket UDP o TCP virtuale a un nodo.
- `node_pub_addr`: restituisce l
- `set_node_profile` / `set_socket_profile`: Sostituzione dei parametri del collegamento.
- `set_blackout` / `set_socket_blackout`: Simulazione di un'interruzione del collegamento.
- `rebind_nat`: Consente al nodo di cambiare IP pubblico, coprendo gli scenari di roaming.
- `node_stat`: Lettura dei conteggi cumulativi di invio/ricezione, perdite di pacchetti ed ECN.
- `now` / `elapsed` / `advance_by` / `step`: Avanzamento del tempo virtuale.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Cattura di pacchetti e tracciamento delle intestazioni per pacchetto.

### `LinkProfile`

Descrive le caratteristiche fisiche e dell'operatore di un collegamento unidirezionale; i valori predefiniti corrispondono a un collegamento pulito da 20 ms:

- `prop_delay`, `jitter`: Ritardo di propagazione e jitter uniforme.
- `bw_bps`, `queue_byte_cap`: Larghezza di banda del collo di bottiglia DropTail e limite della coda.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Bucket a gettoni a velocità singola o doppia, in grado di scartare pacchetti o marcare ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Perdita indipendente e perdita a raffiche Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Rimescolamento e picchi di ritardo a coda pesante.
- `ack_compress_span`: Raggruppamento di piccoli ACK.
- `blackout`, `block_udp`, `mtu`: Interruzione del collegamento, blocco esclusivo di UDP e buco nero MTU del percorso.
- `codel_target`, `codel_interval`, `codel_ecn`: Gestione attiva della coda CoDel.
- `tcp_rto`: Attesa per la ritrasmissione dopo la perdita di un segmento su un canale TCP affidabile.

`SimLinkStat` riassume i byte e i pacchetti inviati/ricevuti per direzione, nonché le cause di perdita (casuale, coda, bucket a gettoni, NAT, MTU, CoDel, buco nero), le marcature ECN e i conteggi di ritrasmissione TCP.

### `SimNat`

`SimNat` è un gateway con stato reale che instrada in base a `NatType`: per il NAT a cono mantiene mappature indipendenti dall'endpoint, per il NAT simmetrico assegna porte in base alla tupla di destinazione e implementa filtri in ingresso indipendenti dall'endpoint, dipendenti dall'indirizzo e dipendenti dalla porta. `with_port_range` può restringere o allargare lo spazio delle porte mappate, per creare scenari a simmetria rigida.

### Avvio delle sessioni

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Avanza invio, ricezione e timer di una coppia di sessioni.
- `drive_flow_li(world, flow_li, step)`: Avanza simultaneamente più gruppi di `SimFlow`, condividendo lo stesso nodo di collo di bottiglia.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Interroga in parallelo due future nel tempo virtuale, adatto a flussi asincroni come l'hole punching.

### Hole punching e relay

`world.host(node_id)` restituisce `SimPunchHost`, che implementa `mpath_punch::PunchHost` e consente l'esecuzione delle strategie reali di hole punching sui nodi di simulazione. `SimControlPair::new(world, ep_a, ep_b, one_way)` genera una coppia di canali di controllo con ritardo di propagazione, implementando sia `ControlChannel` sia `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` aggiunge un header `ChannelData` di 4 byte su qualsiasi collegamento, riutilizzando il traffico relay in base al canale; `RelayQueue::push_drop_oldest` e `PushOutcome` forniscono una coda a dimensione limitata e una politica di scarto, mentre `ChannelDataHdr` gestisce la codifica e decodifica dell'header.

### Cattura di pacchetti e tracciamento

`PcapWriter` scrive in formato libpcap, facilitando l'ispezione con Wireshark; `SimPacketTrace` registra per ogni pacchetto inviato il nodo, il tipo di pacchetto, il numero di sequenza e la lunghezza, utili per verificare l'overhead e il rapporto FEC.

### Crate correlate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Sessione sans-I/O oggetto del test.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Astrazione di collegamento e buffer.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definizioni dei tipi NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Esecuzione della strategia di hole punching sull'host simulato.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementazione della stessa sessione su un runtime reale.
