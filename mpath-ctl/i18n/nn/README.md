# Fråkopla kontrollplanmeldingar

Definerer abstraksjonar for kontrollplanoppstart og signaliseringskanalar. Dei overliggjande laga sender og mottek berre `ControlMsg`-konvoluttar og `PeerEndpoint`-adresser, utan å måtte kjenne til NAT, holslaging eller dataplantypar; koden i protokolllaget er uendra når det underliggjande laget blir bytt ut med SSH, relé eller eigendefinert transport.

Meldingar blir rutar etter namnerommet som `kind` tilhøyrer, og `req_id` knyter førespurnader og svar saman; nyttelasten kan innehalde kva som helst av typane i [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Bruk og grensesnitt

```rust
//! Demonstrerer to kontrollkanalar i minnet som utvekslar ControlMsg, samt koding og dekoding av endepunkt og nyttelast.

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

// No-op-waker: future-ane for minnekanalar er alltid klare med ein gong
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable-en i den tomme implementasjonen derefererer ikkje data-peikaren
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Minnekanalar kan ikkje bli sette på vent"),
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

  // Vilkårlege mpath-codec-typar kan kodast som nyttelast i kontrollmeldingar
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

`ControlMsg { kind, req_id, payload }` er den einaste konvolutten på linea. Kodinga er `[u16 kind | u32 req_id | varint lengd | payload]`, og nyttelasten er avgrensa til `MAX_MSG_PAYLOAD` (64 KiB). Overskriding av grensa gir ein feil.

`new(kind, req_id, payload)` konstruerer ei melding; `in_namespace(&RangeInclusive<u16>)` avgjer om `kind` ligg innanfor det oppgjevne namnerommet.

### Namnerom

| Konstant        | Intervall       | Bruk                                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Økthandshaking og forhandling om fleirvegsmetadata                          |
| `NS_PUNCH`      | 0x0100..=0x01FF | Utveksling av konfigurasjon for holslaging og samordning av samtidig opning |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Holslaging via fleire portar for kjegle-NAT                                 |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Stegprediksjon og portskanning for symmetrisk NAT                           |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Samtidig opning av TCP                                                      |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Eigendefinerte applikasjonsutvidingar                                       |

### `PeerEndpoint` og `EndpointKind`

`EndpointKind` er `Direct`, `Relay`, `Ssh` eller `Custom(u8)` og representerer det underliggjande nettverket som kontrollkanalen blir starta over. `PeerEndpoint { kind, addr }` lagrar utransparente adressebyte, og `new(kind, addr)`, `direct`, `relay` og `ssh` blir brukte til konstruksjon. Adressa kan vere på maksimalt `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Ein etablert kontrollkanal treng berre å implementere fire asynkrone metodar:

- `remote_endpoint()`: adressa til motparten.
- `send(&ControlMsg)`: sender ei melding.
- `recv()`: mottek neste melding og returnerer `Closed` når kanalen er stengd.
- `close()`: stengjer kanalen.

Dei returnerte future-ane har ikkje `Send`-krav og kan brukast direkte i ein tråd-per-kjerne-modell.

### Koding og dekoding av nyttelast

- `encode_payload_vec(value)`: kodar direkte på heapen, utan eit mellombels buffer.
- `decode_payload::<T>(payload)`: dekodar heile nyttelasten og avviser etterfølgjande byte.

### Feil

`Error` dekkjer kodings- og dekodingsfeil `Codec`, I/O-feil `Io`, eigendefinerte feil `Custom`, stengd kanal `Closed`, lengd over grensa `TooLarge`, uventa meldingstype `UnexpectedKind { expected, got }` og tidsavbrot `Timeout`.
