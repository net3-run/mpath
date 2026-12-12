# NAT-Traversal-Koordination, die nicht von der Laufzeit abhängt

`mpath-punch` ist dafür zuständig, nach der NAT zwei Pfade miteinander zu verbinden: Es tauscht den NAT-Typ und die Kandidatenadressen beider Seiten aus, wählt eine Strategie für direkte, konische, symmetrische oder Relay-Verbindungen und übergibt nach erfolgreicher Erkennung die direkt für die Sitzung nutzbare Verbindung. Bei Nichtverfügbarkeit von UDP kann zusätzlich TCP gleichzeitig geöffnet werden.

Das Crate selbst greift weder auf Sockets noch auf die Uhr zu. Sämtliche I/O-Vorgänge laufen über `PunchHost`, sämtliche Signale werden über `PunchSignal` eingespeist. Daher kann dieselbe Strategie sowohl unter einem echten `hio`-Laufzeitumfeld in [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) als auch im deterministischen Simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ausgeführt werden.

## Verwendung und Schnittstellen

```rust
//! Zeigt, wie je nach NAT-Typ beider Seiten eine Traversal-Strategie ausgewählt und die Traversal-Erkennungspakete überprüft werden.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Bei einer konischen NAT gegenüber einer vorhersagbaren symmetrischen NAT wird die Portvorhersage für die symmetrische Seite verwendet.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Erkennungspakete sind auf 32 Byte festgelegt und enthalten eine Magic-Nummer sowie eine CRC32-Prüfung.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Die Gegenseite antwortet mit Pong unter Verwendung ihres eigenen Nonces.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Den vollständigen Code finden Sie unter [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategieauswahl

`select_punch_method(local, remote)` faltet die `NatType`-Werte beider Seiten in eine `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) zusammen und ermittelt über eine Entscheidungstabelle die `PunchMethod`:

- `Direct`: Beide Seiten liegen im öffentlichen Netz, direkte Verbindung.
- `Cone`: Mindestens eine Seite ist offener Typ oder beide Seiten sind konischer Typ.
- `SymToCone`: Kombination aus konischem und symmetrischem Typ.
- `BothEasySym`: Beide Seiten verwenden symmetrisches NAT mit vorhersagbarem Schritt.
- `TcpSimOpen`: Wird vom Aufrufer zusätzlich gewählt, wenn kein UDP-Pfad verfügbar ist; die Entscheidungstabelle liefert diesen Wert nicht zurück.
- `RelayOnly`: Mindestens eine Seite ist unbekannt oder harter symmetrischer Typ, nur Relay möglich.

### `PunchProfile` und Kandidatenadressen

`PunchProfile` enthält `nat`, den vorhersagbaren Schritt `stride`, eine `nonce` zur Konfliktbeilegung sowie bis zu `MAX_CANDIDATE_CNT` `Candidate`-Einträge. Ein `Candidate` besteht aus `LinkAddr`, Priorität und einem Kennzeichen, ob es sich um eine reflektierte Adresse handelt. Es implementiert `Encode` / `Decode` und kann direkt in die Nutzlast einer Kontrollnachricht eingefügt werden.

### `PunchPacket`

Festes 32-Byte-Sondierungspaket: nach magic und Version folgen `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; die letzten 4 Bytes sind CRC32.

- `ping(session_token, sender_nonce, seq)` erzeugt eine Sondierung.
- `pong(local_nonce)` erzeugt eine Antwort.
- `encode_to(buf)` schreibt in den Puffer und liefert die Länge zurück.
- `decode_verify(pkt)` prüft Länge, magic, Version und CRC32.

### `PunchCoordinator`

Vollständiger Ablauf der Koordination einer Punch-Session:

- `negotiate(signal, local, req_id)` tauscht `PunchProfile`-Daten aus, leitet aus der `nonce`-Größe die `GlareRole` ab und liefert das Profil der Gegenseite, die gewählte Methode sowie die Rolle zurück.
- `run_strategy(peer_key, role, ctx, strategy)` führt die Strategie unter dem Schutz von Backoff, Blacklist und der Mutex-Sperre für symmetrisches Punching aus und liefert eine `Vec<PunchedPath>` zurück.

`resolve_glare` ist eine deterministische Schlichtung bei gleichzeitiger Initiation. `PunchBackoff` führt exponentiell mit der Fehleranzahl, `PunchBlacklist` sperrt die Gegenseite nach aufeinanderfolgenden Fehlschlägen vorübergehend und `SymPunchLock` stellt sicher, dass zu jedem Zeitpunkt nur ein schweres symmetrisches Punching läuft.

### Eingebaute Strategien

- `ConePuncher`: Tauscht Kandidatenadressen aus und sendet beidseitig Sondierungen, geeignet für konisches NAT.
- `SymPuncher`: `sym_to_cone()` für konisch gegen symmetrisch, `both_easy_sym()` für beide Seiten mit vorhersagbarem symmetrischem NAT; intern verwendet es `PortSpray`, um in der Nähe vorhergesagter Ports zu sprühen.
- `TcpPuncher`: Wiederverwendung desselben lokalen Ports für ein gleichzeitiges TCP-Öffnen mit Verbindungsvalidierung.

Sie alle implementieren `PunchStrategy` und stellen `method`, `signal_range`, `initiate` sowie `respond` bereit, die von `PunchCoordinator` aufgerufen werden.

### `PunchHost` und `PunchSignal`

`PunchHost` abstrahiert I/O und Uhrzeit: Puffer zuweisen/freigeben, UDP binden, Portpool binden, gleichzeitiges TCP-Öffnen, Schlafen, aktuelle Zeit, reflektierte Adressen und TTL-Einstellungen. Die reale Implementierung findet sich in `HioPunchHost` und `ObfsPunchHost` aus `mpath-hio`, die Simulationsimplementierung in `SimPunchHost`.

`PunchSignal` verlangt lediglich das Senden und Empfangen von `ControlMsg`. `CtlPunchSignal` kann jeden beliebigen `mpath_ctl::ControlChannel` als Signalisierungskanal adaptieren.

### Zugehörige Crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-Typen und Schrittlängen.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrollnachrichten und Signalisierungskanäle.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstraktion für Verbindungen und Adressen.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Echter Socket-Host.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministischer Host und NAT-Simulation.
