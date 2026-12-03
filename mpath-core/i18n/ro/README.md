# Protocol de transport fiabil pe mai multe căi

`MpSession` este o mașină de stări de transport fiabil pe mai multe căi, fără I/O: apelatorul introduce datagramsle primite și `Instant`, iar mașina emite datagramsle de trimis. Handshake, spații de numere de pachet independente pe fiecare cale, retransmitere selectivă între căi, programare a fluxurilor și control al congestiei sunt toate efectuate în interiorul mașinii de stări.

În aceeași sesiune, se pot selecta pe flux canalele de transmitere `Control` / `Highspeed` / `Smooth`; fiecare cale menține două canale de control al congestiei (viteză mare și netedă); căile pot fi adăugate, retrase, preluate pe loc și relegate, pentru mai multe interfețe de rețea, roaming și preluare la defectare.

Nucleul nu depinde de un runtime asincron. Formatul de fir reusește [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritmii de congestie reusește [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc); pentru driverul asincron, a se vedea [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) și [hio](https://atomgit.com/net3/hio).

## Performanță

${ ./bench/overview.md }

## Utilizare și interfață

```rust
//! Demonstrează stabilarea a doi corespondenți `MpSession` fără runtime pe o coadă de buclă în memorie și schimbul de date.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Extrage datagramsle de trimis din acest tur și le transmite pachet cu pachet corespondentului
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

  // Serverul preîmplinește portul local, clientul adaugă activ calea serverului
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handshake dus-întors, până când ambele părți intră în Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Deschide un flux ordonat de viteză mare, scrie și termină
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Rulează reconstrucția corespondentului, extrage blocul complet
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

`new(role, cfg, local_port_li, now)` creează o sesiune; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` interoghează starea conexiunii.

Intrarea de date este `on_datagram(path_id, &[u8], now)` și, fără copiere, `on_datagram_bytes(path_id, Bytes, now)`; valoarea returnată este numărul de octeți consumați. Ieșirea de date este `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` sau `poll_transmit_into` cu `TxSink`, pentru scriere directă în piscina de bufferi a apelatorului. `next_timer(now)` returnează momentul următor necesar pentru rulare.

Interfața de flux: `open_stream(class, ordered)` creează un flux, `queue_send` / `queue_send_or_return` scrie, `finish_stream` termină transmiterea, `poll_chunk` extrage `Chunk { stream, data, fin }`, iar `set_stream_class` permite schimbarea canalului pe loc pentru un flux activ.

Datagramsle nesigure la nivel de sesiune sunt gestionate de `max_datagram_payload`, `queue_datagram` și `poll_datagram`.

### Gestionarea căilor

`add_path` / `add_path_with_caps` / `add_path_with_meta` adaugă o cale și returnează numărul caii. `add_path_with_meta` selectează MTU-ul inițial și pragul de descoperire în funcție de familia de adrese: IPv4 pleacă de la 1340 de octeți, cu prag de 1472; IPv6 pleacă de la 1200 de octeți, cu prag de 1452; sugestia pentru cadre mari poate ajunge la 8972. La prezența `MAY_FRAGMENT`, descoperirea în sus este omisă; când fragmentarea nu este suportată, `on_path_emsgsize` restrânge pragul superior fără RTT, apoi se explorează în sus cu pași de platou și oprire timpurie. Dacă pachetele mici sunt transmise corect, dar cele mari se pierd consecutiv, se detectează o gaură neagră; se revine la 1200 și se repetă descoperirea cu retragere la intervale de 3, 8, 15, 30 secunde.

- `add_path_at` preia pe loc un slot retras cu un link nou, păstrând starea numerelor de pachet de pe linie.
- `retire_path` / `retire_stale_path` retrag o cale specificată sau una fără răspuns de mult timp; `free_path_slot_cnt` interoghează sloturile disponibile pentru recuperare.
- `rebind_path` reasociază corespondentul după o schimbare de adresă; `find_rebind_path` caută căi care pot fi realegate.
- `on_path_lost` marchează o cale ca pierdută; `drain_path` închide calea după evacuarea pachetelor aflate în tranzit.
- `register_peer_addr` / `is_known_peer` mențin adresele corespondent acceptate; `observed_addr` / `announce_observed_addr` gestionează adresele observate prin NAT.

### Fluxuri, congestie și datagrama

`StreamClass` se împarte în `Control` (semnalizare și catalog), `Highspeed` (loturi în prim-plan) și `Smooth` (fundal și latență redusă); ordinea de programare este `Control > Highspeed > Smooth`, iar `Smooth` păstrează un prag minim anti-starvare. `set_congestion_mode(mode, now)` comută modul `mpath-cc` pe toate căile nefiabile.

`PathState` are valorile `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` indică dacă calea mai poate prelua trafic. `CloseReason` distinge închidere normală, depășire, aglomerare, eroare de protocol, respingere, neconcordanță de versiune și neconcordanță de sesiune.

### Observabilitate

`stats()` returnează `SessionStats`, conținând starea, numărul de sesiune, numărul de căi, numărul de căi active, fereastra și octeții în tranzit, rata de livrare și rata de ritm, cel mai mic `srtt`, latența maximă de coadă, rata maximă de pierdere, numărul de pachete retrase, bufferul de recepție și coada de transmitere.

`path_stat_into(&mut Vec<PathStat>)` completează instantaneele pe cale, cu câmpurile `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` oferă interogări individuale.

### Format de fir și FEC

Modulul `wire` exportă antetul de pachet de 11 octeți, cadrele compozabile, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` și `PacketKind` etc., permițând construirea sau verificarea pachetelor independent de sesiune.

Modulul `fec` exportă `FecEncoder`, `FecDecoder` și `FecParityFrame`, oferind corecție forward pe grupe în afara sesiunii; `fec_group_len` și `fec_parity_cnt` din `MpConfig` controlează proporția implicită în sesiune.

### Configurație

| Câmp                               | Valoare implicită | Semnificație                                      |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | MTU inițial și maxim                              |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Fereastra de sesiune                              |
| `path_max`                         | 32                | Limita de căi                                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | Confirmare cu întârziere și reducere de frecvență |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Păstrare vie și timp de așteptare în gol          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | Grupe FEC și număr de pachete de paritate         |
| `cc`                               | implicit          | Configurația controlului de congestie pe cale     |

## Detalii evaluare de performanță

${ ./bench/detail.md }
