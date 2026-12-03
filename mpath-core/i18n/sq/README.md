# Protokoll i transmetimit të besueshëm me shumë shtegje

`MpSession` është automati i gjendjeve për transmetim të besueshëm me shumë shtegje, pa I/O: thirrësi fut datagramat e pranuar dhe `Instant`, dhe nxjerr datagramat në pritje dërgimi. Bashkëpunimi, hapësirat e pavarura të numrave të paketave për çdo shteg, ripërsëritja selektive mbinvaresje, shpërndarja e rrjedhjeve dhe kontrolli i ngarkesës kryhen tërësisht brenda automatit të gjendjeve.

Në të njëjtin sesion, mund të zgjidhen kanale dërgimi `Control` / `Highspeed` / `Smooth` sipas rrjedhjes; çdo shteg mbështet dy kanale kontrolli ngarkese, një me shpejtësi të lartë dhe një të qetë; shtegjet mund të shtohen, të pensionohen, të merren përgjigjeje in-situ dhe të rilidhen, për pajisje me shumë interfejse rrjeti, roaming dhe failover.

Bërthama nuk varhet nga një runtime i asinhron. Formati i linjës ripërdor [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritmi i kontrollit të ngarkesës ripërdor [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), shtyrja asinhrone shih [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dhe [hio](https://atomgit.com/net3/hio).

## Performanca

${ ./bench/overview.md }

## Përdorimi dhe ndërfaqja

```rust
//! Demonstron krijimin e dy kontravendëve `MpSession` pa runtime mbi një radhë kthimi në memorie, dhe shkëmbimin e të dhënave.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Merr datagramat e këtij xhiroje për dërgim, i dorëzon paketa për paketa kontravendës
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Palë serveri përcakton paraprakisht portin lokal, klienti shton aktivisht shtegun e serverit
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Shkëmbim bashkëpunimi rrumbullimës, derisa të dyja palët të hyjnë në gjendjen Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Hap rrjedhje të renditur me shpejtësi të lartë, shkruaj dhe mbyll
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Shtyj ripërkrimin te kontravenda, nxirr bllokun e plotë
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` krijon sesionin; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` shqyrtojnë gjendjen e lidhjes.

Nga ana e të dhënave, hyrja është `on_datagram(path_id, &[u8], now)` dhe `on_datagram_bytes(path_id, Bytes, now)` me zero-copy, kthimi është numri i byte-eve të konsumuara. Dalja është `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ose me `TxSink` përdoret `poll_transmit_into` për shkruarje in-situ në pushtin e buferit të thirrësit. `next_timer(now)` kthen momentin tjetër që kërkon shtyrje.

Ndërfaqja e rrjedhjeve: `open_stream(class, ordered)` krijon rrjedhjen, `queue_send` / `queue_send_or_return` shkruajnë, `finish_stream` përfundon dërgimin, `poll_chunk` nxerr `Chunk { stream, data, fin }`, `set_stream_class` ndryshon kanalin për një rrjedhë aktive in-situ.

Datagramat e pabesueshme në nivel sesioni trajtohen me `max_datagram_payload`, `queue_datagram` dhe `poll_datagram`.

### Menaxhimi i shtegjeve

`add_path` / `add_path_with_caps` / `add_path_with_meta` shtojnë shtegun dhe kthejnë numrin e shtegut. `add_path_with_meta` zgjedh MTU-n e fillestër dhe kufirin e sonimit sipas familjes së adresave: IPv4 nga 1340 byte, kufi 1472; IPv6 nga 1200 byte, kufi 1452; treguesi i kuadroveve të mëdha deri në 8972. Me `MAY_FRAGMENT` anashkalohet sonimi lart; kur fragmentimi nuk mbështetet, `on_path_emsgsize` ngushton kufirin sipër me RTT zero, pastaj sonon lart me hapin e pllakës dhe hapin e ndalesës së hershme. Kur paketat e vogla kalojnë normalisht por të mëdhatë humbasin vazhdimisht, përcaktohet blackhole, rrezet kthehen në 1200 dhe ripërsëritet sonimi me tërheqje 3, 8, 15, 30 sekonda.

- `add_path_at` merr përgjegjësinë e slotit të pensionuar me një lidhje të re in-situ, duke ruajtur gjendjen e numrave të paketave të linjës.
- `retire_path` / `retire_stale_path` pensionojnë shtegun e caktuar ose atë pa përgjigje për kohë të gjatë, `free_path_slot_cnt` numëron slotet e ripërdorshme.
- `rebind_path` rilidh kontravendën pas ndryshimit të adresës, `find_rebind_path` gjen shtegun e rilidhshëm.
- `on_path_lost` shënon shtegun e humbur, `drain_path` mbyll pas zbrazjes së paketave në tranzit.
- `register_peer_addr` / `is_known_peer` mirëmbajnë adresat e pranueshme të kontravendës, `observed_addr` / `announce_observed_addr` trajtojnë adresat e vëzhguara NAT.

### Rrjedhje, ngarkesë dhe datagrama

`StreamClass` ndahet në `Control` (sinjalizim dhe katalog), `Highspeed` (masë para skenës) dhe `Smooth` (pas skenës dhe vonesë e ulët); rendi i shpërndarjes është `Control > Highspeed > Smooth`, `Smooth` ruan kufirin e poshtëm kundër buktimit. `set_congestion_mode(mode, now)` ndërron modin e `mpath-cc` për të gjitha shtegjet jo-të-besueshme.

`PathState` ka vlerat `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` përcakton nëse shtegu mund të mbajë akoma trafik. `CloseReason` dallon mbylljen normale, kufi kohe, e zënë, gabim protokoll, refuzim, mosputhje versioni dhe mosputhje sesioni.

### Vëzhgimi

`stats()` kthen `SessionStats`, përfshin gjendjen, numrin e sesionit, numrin e shtegjeve, shtegjet aktive, dritaren dhe byte-et në tranzit, shpejtësinë e dorëzimit dhe shpejtësinë e ritmit (pacing), `srtt` minimal, vonesa maksimale radhore, humbja më e keqe e paketave, numri i ripërsëritjeve, buferi i marrjes dhe radha e dërgimit.

`path_stat_into(&mut Vec<PathStat>)` plotëson pamjen e çdo shtegu, fushat përfshijnë `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ofrojnë shqyrtime të veçanta.

### Formati i linjës dhe FEC

Moduli `wire` eksporton kokën e paketave me 11 byte, kornizat e kombinuara, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` dhe `PacketKind`, mund të ndërtohen ose kontrollohen paketat jashtë sesionit.

Moduli `fec` eksporton `FecEncoder`, `FecDecoder` dhe `FecParityFrame`, ofron FEC me grupe jashtë sesionit; `fec_group_len` dhe `fec_parity_cnt` në `MpConfig` kontrollojnë raportin e parapërcaktuar brenda sesionit.

### Konfigurimi

| Fusha                              | Vlera e parapërcaktuar | Kuptimi                                          |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472            | MTU fillestare dhe kufi                          |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB         | Dritarja e sesionit                              |
| `path_max`                         | 32                     | Kufiri i shtegjeve                               |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16              | Vonesa dhe ulja frekuencës së konfirmimit        |
| `keepalive` / `idle_timeout`       | 15 s / 60 s            | Ruajtje gjallërie dhe kufi kohe pushimi          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                  | Grupa FEC dhe numri i paketave të paritetit      |
| `cc`                               | e parapërcaktuara      | Konfigurimi i kontrollit të ngarkesës së shtegut |

## Detajet e vlerësimit të performancës

${ ./bench/detail.md }
