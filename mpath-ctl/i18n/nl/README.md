# Ontkoppelde controlevlakberichten

Definieert abstracties voor het opstarten van het controlevlak en voor signaleringskanalen. Hogere lagen verzenden en ontvangen uitsluitend `ControlMsg`-enveloppen en `PeerEndpoint`-adressen en hoeven niets te weten van NAT, hole punching of het type dataplane; wanneer de onderliggende laag wordt vervangen door SSH, een relay of aangepast transport, blijft de code van de protocollaag ongewijzigd.

Berichten worden gerouteerd volgens de naamruimte waartoe `kind` behoort, waarbij `req_id` verzoeken en antwoorden aan elkaar koppelt; de payload kan een willekeurig [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-type bevatten.

## Gebruik en interfaces

```rust
//! Demonstreert hoe twee controlekanalen in het geheugen ControlMsg uitwisselen en eindpunten en payloads coderen en decoderen.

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

// No-op-waker: de future van een geheugenkanaal is altijd onmiddellijk gereed
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: de vtable van de lege implementatie dereferencet de data-pointer nooit
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Geheugenkanalen kunnen niet in de wachtstand raken"),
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

  // Elk mpath-codec-type kan als payload van een controlebericht worden gecodeerd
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

`ControlMsg { kind, req_id, payload }` is de enige envelop die over de lijn wordt verzonden. De codering is `[u16 kind | u32 req_id | varint lengte | payload]`, met een payloadlimiet van `MAX_MSG_PAYLOAD` (64 KiB); bij overschrijding wordt een fout geretourneerd.

`new(kind, req_id, payload)` maakt een bericht; `in_namespace(&RangeInclusive<u16>)` controleert of `kind` binnen de opgegeven naamruimte valt.

### Naamruimten

| Constante       | Bereik          | Gebruik                                                                           |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sessiehandshake en onderhandeling over multipadmetadata                           |
| `NS_PUNCH`      | 0x0100..=0x01FF | Uitwisseling van hole-punchingconfiguratie en coördinatie van gelijktijdig openen |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Hole punching via meerdere poorten bij cone-NAT                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Stapsgewijze voorspelling en poortscans bij symmetrische NAT                      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Gelijktijdige TCP-opening                                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Aangepaste uitbreidingen voor toepassingen                                        |

### `PeerEndpoint` en `EndpointKind`

`EndpointKind` is `Direct`, `Relay`, `Ssh` of `Custom(u8)` en geeft aan via welk onderliggend netwerk het controlekanaal wordt opgezet. `PeerEndpoint { kind, addr }` bevat ondoorzichtige adresbytes; `new(kind, addr)`, `direct`, `relay` en `ssh` worden gebruikt voor de constructie. De maximale adreslengte is `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

Een opgezet controlekanaal hoeft slechts vier asynchrone methoden te implementeren:

- `remote_endpoint()`: het adres van de tegenpartij.
- `send(&ControlMsg)`: verzendt een bericht.
- `recv()`: ontvangt het volgende bericht en retourneert `Closed` wanneer het kanaal is gesloten.
- `close()`: sluit het kanaal.

De geretourneerde futures hebben geen `Send`-restrictie en zijn direct bruikbaar in een thread-per-core-model.

### Payloads coderen en decoderen

- `encode_payload_vec(value)`: codeert rechtstreeks op de heap, zonder tijdelijke buffer.
- `decode_payload::<T>(payload)`: decodeert de volledige payload en verwerpt overtollige bytes aan het einde.

### Fouten

`Error` omvat coderings- en decoderingsfouten `Codec`, I/O-fouten `Io`, aangepaste fouten `Custom`, een gesloten kanaal `Closed`, overschrijding van de lengtelimiet `TooLarge`, een afwijkend berichttype `UnexpectedKind { expected, got }` en time-out `Timeout`.
