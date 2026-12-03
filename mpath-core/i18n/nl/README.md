# Multi-pad betrouwbaar transportprotocol

`MpSession` is een I/O-vrije multi-pad betrouwbaar transport statemachine: de aanroeper voert ontvangen datagrammen en `Instant` in en haalt te verzenden datagrammen op. Handshaking, per pad onafhankelijke pakketnumerruimtes, selectieve hertransmissie over paden, stroomplanning en congestiecontrole worden allemaal binnen de statemachine afgehandeld.

Binnen dezelfde sessie kan per stroom een `Control` / `Highspeed` / `Smooth`-verzendkanaal worden gekozen; elk pad onderhoudt twee congestiecontrolekanalen, snel en soepel. Paden kunnen worden toegevoegd, uitgefaseerd, op locatie overgenomen en hergebonden, voor meervoudige netwerkkaarten, roamen en failover.

De kern is onafhankelijk van een asynchrone runtime. Het draadformaat hergebruikt [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), de congestiealgoritmen hergebruiken [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), voor asynchrone drivers zie [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) en [hio](https://atomgit.com/net3/hio).

## Prestaties

${ ./bench/overview.md }

## Gebruik en interface

```rust
//! Demontreert het opzetten van twee runtime-vrije `MpSession`-peers op een geheugeneen luswachtrij en het wisselen van data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Haal de te verzenden datagrammen van deze ronde op en geef ze pak per pak door aan de peer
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

  // Server is vooraf met een lokale poort geconfigureerd; client voegt het serverpad actief toe
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Wissel de handshaking heen en weer totdat beide partijen Active zijn
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Open een snelle geordende stroom, schrijf en sluit af
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Drijf de herassemblage aan de peerzijde en haal volledige blokken op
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

`new(role, cfg, local_port_li, now)` maakt een sessie; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` vragen de verbindingstoestand op.

De data-ingang is `on_datagram(path_id, &[u8], now)` en de zero-copy variant `on_datagram_bytes(path_id, Bytes, now)`; de terugkeerwaarde is het aantal verbruikte bytes. De data-uitgang is `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, of via `TxSink`-`poll_transmit_into` in-place schrijven in de bufferpool van de aanroeper. `next_timer(now)` levert het volgende moment op waarop een drive nodig is.

Stroominterface: `open_stream(class, ordered)` maakt een stroom, `queue_send` / `queue_send_or_return` schrijft, `finish_stream` beëindigt het verzenden, `poll_chunk` haalt `Chunk { stream, data, fin }` op, en `set_stream_class` wisselt het kanaal van een actieve stroom in-place.

Sessieniveau-onbetrouwbare datagrammen worden afgehandeld door `max_datagram_payload`, `queue_datagram` en `poll_datagram`.

### Padbeheer

`add_path` / `add_path_with_caps` / `add_path_with_meta` voegt een pad toe en retourneert het padnummer. `add_path_with_meta` selecteert op adresfamilie de initiële MTU en de ontdekkinglimiet: IPv4 start bij 1340 bytes, limiet 1472; IPv6 start bij 1200 bytes, limiet 1452; jumbo-frame-hint tot 8972. Met `MAY_FRAGMENT` wordt het omhoog ontdekken overgeslagen; bij fragmentatievrije ondersteuning verlaagt `on_path_emsgsize` de bovengrens met nul RTT, waarna omhoog wordt ontdekt met plateau- en early-stop-stappen. Als kleine pakketten normaal aankomen maar grote pakketten continu verloren gaan, wordt een black hole vastgesteld: de MTU wordt teruggezet naar 1200 en herontdekt met backoff van 3, 8, 15, 30 seconden.

- `add_path_at` neemt met een nieuw circuit een uitgefaseerde slot in-place over en behoudt de pakketnumertoestand van de lijn.
- `retire_path` / `retire_stale_path` faseert een opgegeven of langdurig niet-reagerend pad uit; `free_path_slot_cnt` telt de herbruikbare slots.
- `rebind_path` bindt de peer opnieuw bij na een adreswijziging; `find_rebind_path` zoekt paden die kunnen worden hergebonden.
- `on_path_lost` markeert het pad als verloren; `drain_path` sluit het pad af nadat de in-flight-pakketten zijn afgevoerd.
- `register_peer_addr` / `is_known_peer` beheert acceptabele peer-adressen; `observed_addr` / `announce_observed_addr` behandelt NAT-observeerbare adressen.

### Stromen, congestie en datagrammen

`StreamClass` onderscheidt `Control` (signaling en directory), `Highspeed` (frontend-batch) en `Smooth` (backend en lage latentie); de dispatchvolgorde is `Control > Highspeed > Smooth`, waarbij `Smooth` een anti-starvatondergrens behoudt. `set_congestion_mode(mode, now)` schakelt voor alle niet-betrouwbare paden over naar een ander `mpath-cc`-modus.

`PathState` is `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` bepaalt of het pad nog traffic kan dragen. `CloseReason` onderscheidt normaal sluiten, time-out, bezet, protocolfout, afgewezen, versiemismatch en sessiemismatch.

### Monitoring

`stats()` retourneert `SessionStats` met onder meer toestand, sessienummer, aantal paden, aantal actieve paden, venster- en in-flight-bytes, leverbare en pacing-snelheid, minimale `srtt`, maximale wachtrijlatentie, hoogste verliespercentage, aantal hertransmissies, ontvangstbuffer en verzendswachtrij.

`path_stat_into(&mut Vec<PathStat>)` vult een per-pad-snapshot; de velden zijn `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` bieden individuele opvragen.

### Draadformaat en FEC

Het `wire`-module exporteert een 11-byte paktkop, composeerbare frames, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` en `PacketKind`; deze types kunnen buiten een sessie om pakketten construeren of inspecteren.

Het `fec`-module exporteert `FecEncoder`, `FecDecoder` en `FecParityFrame` voor grouped forward error correction buiten de sessie; `fec_group_len` en `fec_parity_cnt` in `MpConfig` bepalen de verhouding binnen de sessie.

### Configuratie

| Veld                               | Standaard      | Betekenis                            |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Initiale en maximale MTU             |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sessievenster                        |
| `path_max`                         | 32             | Maximum aantal paden                 |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ACK-latentie en frequentieverlaging  |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive en idle-time-out           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-groottewas en pariteitspakketten |
| `cc`                               | Standaard      | Padcongestiecontrole-configuratie    |

## Prestatietestdetails

${ ./bench/detail.md }
