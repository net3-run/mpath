# Entkoppelte Kontroll-Ebenen-Nachrichten

Definiert die Abstraktion für das Starten der Kontroll-Ebene und für Signalisierungs-Kanäle. Die obere Schicht sendet und empfängt ausschließlich `ControlMsg`-Hüllen und `PeerEndpoint`-Adressen, ohne NAT, Port-Punching oder Datenebenentypen kennen zu müssen; wenn die untere Schicht durch SSH, Relay oder einen benutzerdefinierten Transport ersetzt wird, bleibt der Protokollschicht-Code unverändert.

Nachrichten werden nach dem Namespace des Felds `kind` geroutet, und `req_id` verknüpft Anfrage und Antwort; die Nutzlast kann beliebige [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-Typen tragen.

## Verwendung und Schnittstellen

```rust
//! Demonstriert den Austausch von ControlMsg zwischen zwei Speicher-Kontrollkanälen sowie die Kodierung und Dekodierung von Endpunkten und Nutzlasten.

use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};

use mpath_ctl::{
  ControlChannel, ControlMsg, Error, NS_SESSION, PeerEndpoint, Result, decode_payload,
  encode_payload_vec,
};

struct MemChannel {
  remote: PeerEndpoint,
  tx: Rc<RefCell<VecDeque<ControlMsg>>>,
  rx: Rc<RefCell<VecDeque<ControlMsg>>>,
}

impl ControlChannel for MemChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> Result<()> {
    self.tx.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv(&self) -> Result<ControlMsg> {
    self.rx.borrow_mut().pop_front().ok_or(Error::Closed)
  }

  async fn close(&self) -> Result<()> {
    Ok(())
  }
}

// Inoperativer Waker: Das Future des Speicherkanals ist stets sofort bereit
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Die leere Vtable-Implementierung dereferenziert den data-Pointer nicht
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Ein Speicherkanal hängt niemals auf"),
  }
}

fn main() -> Result<()> {
  let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
  let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
  let cli = MemChannel {
    remote: PeerEndpoint::direct(b"node-b"),
    tx: Rc::clone(&a_to_b),
    rx: Rc::clone(&b_to_a),
  };
  let srv = MemChannel {
    remote: PeerEndpoint::direct(b"node-a"),
    tx: b_to_a,
    rx: a_to_b,
  };

  // Jeder mpath-codec-Typ kann als Nutzlast einer Kontrollnachricht kodiert werden
  let payload = encode_payload_vec(&(7u32, "hi"))?;
  let msg = ControlMsg::new(*NS_SESSION.start(), 1, payload);
  assert!(msg.in_namespace(&NS_SESSION));

  block_ready(cli.send(&msg))?;
  let got = block_ready(srv.recv())?;
  let (id, text): (u32, String) = decode_payload(&got.payload)?;
  assert_eq!((id, text.as_str()), (7, "hi"));

  assert_eq!(srv.remote_endpoint(), &PeerEndpoint::direct(b"node-a"));
  block_ready(cli.close())?;
  Ok(())
}
```

### `ControlMsg`

`ControlMsg { kind, req_id, payload }` ist die einzige Nachrichten-Hülle auf der Leitung. Sie wird kodiert als `[u16 kind | u32 req_id | varint Länge | payload]`; die Nutzlast ist auf `MAX_MSG_PAYLOAD` (64 KiB) begrenzt, bei Überschreitung wird ein Fehler zurückgegeben.

`new(kind, req_id, payload)` erstellt die Nachricht; `in_namespace(&RangeInclusive<u16>)` prüft, ob `kind` in den angegebenen Namespace fällt.

### Namespaces

| Konstante       | Bereich         | Verwendung                                                           |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sitzungshandshake und Mehrpfad-Metadaten-Verhandlung                 |
| `NS_PUNCH`      | 0x0100..=0x01FF | Punching-Konfigurationsaustausch und simultane-Öffnungs-Koordination |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konischer NAT-Mehrport-Punching                                      |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Symmetrischer NAT-Schritt-Prädiktion und Port-Scan                   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP-simultane Öffnung                                                |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Benutzerspezifische Anwendungserweiterung                            |

### `PeerEndpoint` und `EndpointKind`

`EndpointKind` ist `Direct`, `Relay`, `Ssh` oder `Custom(u8)` und bezeichnet das unterliegende Netzwerk für die Eröffnung des Kontrollkanals. `PeerEndpoint { kind, addr }` speichert intransparente Adressbytes; `new(kind, addr)`, `direct`, `relay`, `ssh` dienen zum Konstruieren; die Adresslänge ist auf `MAX_ENDPOINT_LEN` (1024 Byte) begrenzt.

### `ControlChannel`

Ein etablierter Kontrollkanal muss lediglich vier asynchrone Methoden implementieren:

- `remote_endpoint()`: Adresse der Gegenpartei.
- `send(&ControlMsg)`: Senden einer Nachricht.
- `recv()`: Empfangen der nächsten Nachricht; bei Kanalabschluss wird `Closed` zurückgegeben.
- `close()`: Kanal schließen.

Die zurückgegebenen Futures unterliegen keiner `Send`-Einschränkung; ein Thread-per-Core-Modell kann sie direkt verwenden.

### Nutzlast-Kodierung/ Dekodierung

- `encode_payload_vec(value)`: Kodiert direkt auf dem Heap und verzichtet auf einen Zwischenspeicher.
- `decode_payload::<T>(payload)`: Dekodiert die vollständige Nutzlast und lehnt nachfolgende Bytes ab.

### Fehler

`Error` deckt Koder-/Decoder-Fehler `Codec`, I/O-Fehler `Io`, benutzerdefinierte Fehler `Custom`, Kanalabschluss `Closed`, Längenüberschreitung `TooLarge`, ungültiger Nachrichtentyp `UnexpectedKind { expected, got }` und Timeout `Timeout` ab.
