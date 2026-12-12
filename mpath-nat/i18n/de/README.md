# NAT-Verhaltensklassifizierung und STUN-Kodierung/Dekodierung

`mpath-nat` ist eine I/O-freie Bibliothek zur NAT-Erkennung: Sie fasst die durch STUN-Detektion ermittelten Mapping-Adressen in 9 NAT-Verhaltenstypen zusammen und beurteilt anhand der Portverschiebung, ob ein symmetrisches NAT vorhersagbar ist und ob ein direkter Hole-Punching-Versuch möglich ist.

Dieses Crate bietet zudem die Kodierung und Dekodierung von STUN-Binding-Nachrichten gemäß RFC 5389, die Analyse von Port-Mapping-Nachrichten für NAT-PMP und PCP sowie EWMA- und Hedge-Verzögerungsberechnungen für wiederverwendbare gleichzeitige Detektionen.

## Verwendung und Schnittstellen

```rust
//! Demonstration der Kodierung/Dekodierung von STUN-Binding-Nachrichten und der Klassifizierung von NAT-Verhalten.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Anfrage kodieren und zurücklesen, um FINGERPRINT und Feldinhalte zu überprüfen
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Antwort mit Mapping-Adresse erstellen und dekodieren
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // NAT-Verhalten anhand der Beobachtungen bestimmen: Mapping bleibt unverändert und es wurde keine Antwort mit geänderter IP/Port empfangen
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Den vollständigen Code finden Sie unter [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Ein Enum mit 9 Werten, abgestimmt auf RFC 5780 und symmetrische NATs mit vorhersagbarem Schritt:

- `OpenInternet`: Die lokale öffentliche Adresse stimmt mit der Mapping-Adresse überein.
- `NoPat`: Öffentliche IP, aber der Port wird 1:1 umgeschrieben.
- `FullCone`, `Restricted`, `PortRestricted`: Kegelförmige NATs mit Endpunkt-unabhängigem Mapping; die Unterschiede liegen in den Bedingungen für eingehende Filterung.
- `Symmetric`: Der Mapping-Port ändert sich je nach Zieladresse, die Verschiebung ist nicht vorhersagbar.
- `SymUdpFirewall`: Lässt nur Ziele zu, für die bereits eine ausgehende Verbindung besteht; das Mapping selbst ändert sich nicht mit dem Ziel.
- `SymmetricEasyInc`, `SymmetricEasyDec`: Der Port wird um einen festen positiven bzw. negativen Schritt erhöht; das Verhalten ist vorhersagbar und kann für Port-Spraying genutzt werden.

Hilfsfunktionen zur Beurteilung: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Für die Serialisierung stehen `as_u8` / `from_u8` bereit; die Schnittstellen `Encode` / `Decode` sind implementiert.

### `NatClassifier`

`NatProbeInput` erfasst alle Rohbeobachtungen einer einzelnen Detektion:

- `local_addr`: Lokal gebundene Adresse.
- `mapped_primary`: Externe Adresse, die vom primären STUN-Endpunkt gemeldet wird.
- `mapped_other`: Mapping, das durch eine Anfrage an einen zweiten STUN-Endpunkt über denselben lokalen Socket ermittelt wird.
- `mapped_stun_li`: Mehrere unabhängige STUN-Mappings, die in Abfragereihenfolge erfasst werden.
- `recv_change_ip_port`, `recv_change_port`: Gibt an, ob die RFC-5780-Antworten mit geänderter IP bzw. geändertem Port eingetroffen sind.
- `port_sample_li`: Mapping-Ports aus mehreren aufeinanderfolgenden Bindings, zur Ableitung des Schritts.

`NatClassifier::classify(&input)` gibt `NatReport { nat, mapped, stride }` zurück. `stride` ist der abgeleitete Portschritt; falls keine Ableitung möglich ist, beträgt er 0.

### STUN-Nachrichten

`StunReq` steht für eine Binding Request und enthält die 12 Byte `tx_id`, `change_ip`, `change_port` sowie `add_fingerprint`. `encode_to(&mut buf)` schreibt die Nachricht und gibt ihre Länge zurück; `decode_from(pkt)` überprüft das Magic Cookie und den FINGERPRINT. `StunResp` enthält die beiden optionalen Endpunkte `mapped` und `other` und bietet dieselben Kodierungs- und Dekodierungsschnittstellen.

### Port-Mapping

- `MapRequest` + `MapProtocol`: `encode_natpmp` erzeugt eine NAT-PMP-Anfrage, `encode_pcp` eine PCP-Anfrage.
- `decode_natpmp_map` / `decode_pcp_map`: Analysieren die Antwort und liefern `MapLease` bzw. `PcpMapResponse`.
- `renew_after_sec`: Gibt anhand der Lease-Dauer den Zeitpunkt für eine Erneuerung an.

### Verzögerungsschätzung

`EwmaRtt` verarbeitet erfolgreiche Stichproben mit `record_ok(rtt_us)` (Alpha = 1/4), führt bei `record_fail(now_ns)` eine exponentielle Backoff-Phase ein und gibt mit `in_cooldown` an, ob sich die Komponente noch in der Kühlphase befindet.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` nimmt das 75. Perzentil der RTT-Werte, multipliziert es mit 1,5 und begrenzt das Ergebnis innerhalb des angegebenen Bereichs; dient als Hedge-Verzögerung für gleichzeitige Anfragen. Fehlen Stichproben, wird `fallback` zurückgegeben.

### Verwandte Crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): Binäres Lesen/Schreiben sowie `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Wählt auf Basis der Klassifizierungsergebnisse eine Hole-Punching-Strategie aus.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Simuliert ein NAT-Gateway mit 9 Zuständen.
