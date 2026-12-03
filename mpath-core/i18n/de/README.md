# Zuverlässiges Multi-Pfad-Übertragungsprotokoll

`MpSession` ist eine I/O-freie Multi-Pfad-Verlässlichkeits-Übertragungsstatusmaschine: Der Aufrufende übergibt empfangene Datengramme zusammen mit `Instant` und erhält im Gegenzug die ausstehenden Datengramme. Handshake, unabhängige Paketnummernräume pro Pfad, selektive Übertragung über Pfade hinweg, Stream-Scheduling und Staukontrolle werden vollständig innerhalb der Statusmaschine abgewickelt.

Innerhalb derselben Sitzung kann pro Stream der Sende-Kanal `Control` / `Highspeed` / `Smooth` gewählt werden; jeder Pfad unterhält separate Staukontrollkanäle für Hochgeschwindigkeit und Glättung. Pfade können hinzugefügt, in den Ruhestand versetzt, an Ort und Stelle übernommen und neu gebunden werden – für Multi-NIC, Roaming und Failover.

Die Kernkomponente hängt nicht von einer asynchronen Laufzeitumgebung ab. Das Drahtformat wird aus [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) wiederverwendet, die Staualgorithmen aus [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), für den asynchronen Antrieb siehe [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) und [hio](https://atomgit.com/net3/hio).

## Leistung

${ ./bench/overview.md }

## Verwendung und Schnittstellen

```rust
//! Demonstriert das Aufstellen zweier `MpSession`-Peer-Endpunkte über eine in-Memory-Loopback-Queue sowie den Datenaustausch zwischen ihnen.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Liefert die ausstehenden Datengramme dieses Durchlaufs ab und übergibt sie paketweise dem Gegenpart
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

  // Server stellt den lokalen Port voraus; Client fügt aktiv den Serverpfad hinzu
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handshake hin und her, bis beide Seiten den Zustand Active erreicht haben
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Öffnet einen geordneten Hochgeschwindigkeitsstream, schreibt Daten und beendet den Stream
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Treibt die Reassembling auf der Gegenseite an und liefert vollständige Blöcke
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

`new(role, cfg, local_port_li, now)` erstellt eine Sitzung; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` fragen den Verbindungszustand ab.

Der Dateneingang sind `on_datagram(path_id, &[u8], now)` sowie die Null-Copy-Variante `on_datagram_bytes(path_id, Bytes, now)`; der Rückgabewert ist die verbrauchte Byteanzahl. Der Daten-Ausgang ist `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` oder `poll_transmit_into` über `TxSink` zum In-Platz-Schreiben in den Aufrufer-Pufferpool. `next_timer(now)` liefert den nächsten Zeitpunkt, an dem angetrieben werden muss.

Streamschnittstelle: `open_stream(class, ordered)` erstellt einen Stream, `queue_send` / `queue_send_or_return` schreiben, `finish_stream` beendet das Senden, `poll_chunk` liefert `Chunk { stream, data, fin }`, `set_stream_class` wechselt den Kanal eines aktiven Streams an Ort und Stelle.

Sitzungsweite unzuverlässige Datengramme werden über `max_datagram_payload`, `queue_datagram` und `poll_datagram` abgewickelt.

### Pfadverwaltung

`add_path` / `add_path_with_caps` / `add_path_with_meta` hängen Pfade an und geben die Pfadnummer zurück. `add_path_with_meta` wählt den initialen MTU und die Erkundungsobergrenze nach Adressfamilie: IPv4 startet bei 1340 Byte, Obergrenze 1472; IPv6 startet bei 1200 Byte, Obergrenze 1452; ein Jumbo-Frame-Hinweis reicht bis 8972. Bei gesetztem `MAY_FRAGMENT` wird die Aufwärts-Erkundung übersprungen; wenn keine Fragmentierung unterstützt wird, verengt `on_path_emsgsize` die Obergrenze mit null RTT, woraufhin in definierten Schritten mit Frühstopp nach oben erkundet wird. Wenn kleine Pakete ankommen, große jedoch fortlaufend verloren gehen, wird ein Blackhole festgestellt; der MTU wird auf 1200 gesenkt und mit 3, 8, 15 bzw. 30 s Backoff erneut erkundet.

- `add_path_at` übernimmt einen inaktivierten Slot an Ort und Stelle mit der neuen Verbindung und erhält den Paketnummernzustand der Leitung.
- `retire_path` / `retire_stale_path` versetzen einen bestimmten oder lange nicht antwortenden Pfad in den Ruhestand; `free_path_slot_cnt` fragt die verfügbaren, wiederverwendbaren Slots ab.
- `rebind_path` bindet den Gegenpart nach einer Adressänderung neu; `find_rebind_path` findet Pfade, die umgebunden werden können.
- `on_path_lost` markiert einen Pfad als verloren; `drain_path` schließt den Pfad, nachdem die in-transit-Pakete geleert wurden.
- `register_peer_addr` / `is_known_peer` pflegen die akzeptierten Gegenpart-Adressen; `observed_addr` / `announce_observed_addr` behandeln NAT-beobachtete Adressen.

### Ströme, Stau und Datengramme

`StreamClass` unterscheidet `Control` (Signaling und Verzeichnisse), `Highspeed` (Hintergrund-Batch) und `Smooth` (Hintergrund und niedrige Latenz); die Scheduling-Reihenfolge lautet `Control > Highspeed > Smooth`, wobei `Smooth` eine Anti-Hunger-Untergrenze erhält. `set_congestion_mode(mode, now)` schaltet den `mpath-cc`-Modus für sämtliche nicht zuverlässigen Pfade um.

`PathState` kennt die Zustände `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` prüft, ob der Pfad noch Verkehr tragen kann. `CloseReason` unterscheidet normales Schließen, Timeout, Beschäftigt, Protokollfehler, Abweisung, Versions- und Sitzungs-Mismatch.

### Überwachung

`stats()` liefert `SessionStats` mit Status, Sitzungsnummer, Pfadanzahl, aktiven Pfade, Fenster- und In-Transit-Bytes, Liefer- und Pacing-Rate, minimale `srtt`, maximale Warteschlangenverzögerung, schlechteste Paketverlusrate, Übertragungsanzahl, Empfangspuffer und Sende-Queue.

`path_stat_into(&mut Vec<PathStat>)` füllt ein pro-Pfad-Snapshot; die Felder umfassen `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` bieten Einzelwert-Abfragen.

### Drahtformat und FEC

Das `wire`-Modul exportiert den 11-Byte-Paketkopf, komposable Frames sowie die Typen `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` und `PacketKind` u. a., sodass Datengramme auch ohne Sitzungskontext konstruiert oder geprüft werden können.

Das `fec`-Modul exportiert `FecEncoder`, `FecDecoder` und `FecParityFrame` für blockweises Forward Error Correction außerhalb der Sitzung; `fec_group_len` und `fec_parity_cnt` in `MpConfig` steuern die Standardproportionen innerhalb der Sitzung.

### Konfiguration

| Feld                               | Standardwert   | Bedeutung                                |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Initialer und maximaler MTU              |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sitzungs-Fenster                         |
| `path_max`                         | 32             | Pfadlimit                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Verzögerte und gedrosselte Bestätigung   |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive und Idle-Timeout               |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-Gruppengröße und Paritätspaketanzahl |
| `cc`                               | Standard       | Staukontrollkonfiguration pro Pfad       |

## Leistungstest-Details

${ ./bench/detail.md }
