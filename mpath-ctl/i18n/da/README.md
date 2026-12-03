# Afkoblede kontrolplansbeskeder

Definerer abstraktioner for kontrolplanets opstarts- og signaleringskanaler. Det overliggende lag sender og modtager kun `ControlMsg`-konvolutter og `PeerEndpoint`-adresser og behøver ikke kende til NAT, hulgennemtrængning eller dataplanstyper; når underlaget udskiftes med SSH, relay eller en brugerdefineret transport, ændres protokollagets kode ikke.

Beskeden rutes efter det namespace, som `kind` tilhører, og `req_id` bruges til at knytte anmodninger og svar sammen; nyttelasten kan indeholde enhver [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-type.

## Brug og grænseflade

```rust
//! Demonstrerer to in-memory-kontrolkanaler, der udveksler ControlMsg, samt ind- og afkodning af endepunkter og nyttelast.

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

// No-op-waker: in-memory-kanalens future er altid straks klar
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: En vtable med tom implementering vil ikke dereferere data-pegeren
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("in-memory-kanal kan ikke gå i pending"),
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

  // Enhver mpath-codec-type kan indkodes som nyttelast i en kontrolplansbesked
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

`ControlMsg { kind, req_id, payload }` er den eneste wire-konvolut. Den kodes som `[u16 kind | u32 req_id | varint længde | payload]`, nyttelastgrænsen er `MAX_MSG_PAYLOAD` (64 KiB), og overskridelse returnerer en fejl.

`new(kind, req_id, payload)` konstruerer en besked; `in_namespace(&RangeInclusive<u16>)` afgør, om `kind` ligger inden for det angivne namespace.

### Namespace

| Konstant        | Interval        | Formål                                                                            |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sessionshandshake og forhandling af multipath-metadata                            |
| `NS_PUNCH`      | 0x0100..=0x01FF | Udveksling af hulgennemtrængningskonfiguration og koordinering af samtidig åbning |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Hulgennemtrængning på flere porte med konisk NAT                                  |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Trinforudsigelse og portscanning med symmetrisk NAT                               |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP samtidig åbning                                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Brugerdefinerede applikationsudvidelser                                           |

### `PeerEndpoint` og `EndpointKind`

`EndpointKind` er `Direct`, `Relay`, `Ssh` eller `Custom(u8)` og angiver det underliggende netværk for opstartskontrolkanalen. `PeerEndpoint { kind, addr }` gemmer uigennemsigtige adressebytes; `new(kind, addr)`, `direct`, `relay`, `ssh` bruges til konstruktion; adressegrænsen er `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

En etableret kontrolkanal skal kun implementere fire asynkrone metoder:

- `remote_endpoint()`: Modpartens adresse.
- `send(&ControlMsg)`: Sender en besked.
- `recv()`: Modtager den næste besked; returnerer `Closed`, når kanalen lukkes.
- `close()`: Lukker kanalen.

Den returnerede future har ikke en `Send`-begrænsning og kan bruges direkte i thread-per-core-modellen.

### Kodning og afkodning af nyttelast

- `encode_payload_vec(value)`: Koder direkte på heapen og sparer en midlertidig buffer.
- `decode_payload::<T>(payload)`: Afkoder hele nyttelasten og afviser efterfølgende bytes.

### Fejl

`Error` dækker kodekfejl `Codec`, I/O-fejl `Io`, brugerdefinerede fejl `Custom`, kanal lukket `Closed`, længdeoverskridelse `TooLarge`, uoverensstemmende beskedtype `UnexpectedKind { expected, got }` og timeout `Timeout`.
