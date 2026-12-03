# Frikoblede kontrollplanmeldinger

Definerer en abstraksjon for kontrollplan-oppstart og signaliseringskanal. Overliggende lag sender og mottar bare `ControlMsg`-konvolutter og `PeerEndpoint`-adresser og trenger ikke å kjenne til NAT, hulltaking eller dataplan-typer; når det underliggende laget byttes ut med SSH, relay eller egendefinert transport, endres ikke protokollagskoden.

Meldinger rutes etter navnerommet som `kind` tilhører, og `req_id` brukes til å knytte sammen forespørsel og svar; nyttelasten kan være av en hvilken som helst [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-type.

## Bruk og grensesnitt

```rust
//! Demonstrerer to kontrollkanaler i minnet som utveksler ControlMsg, og koder og dekoder endepunkter og nyttelast.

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

// No-op-waker: future for minnekanalen er alltid umiddelbart klar
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: En vtable med tom implementasjon vil ikke dereferere data-pekeren
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("minnekanalen vil ikke bli hengende"),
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

  // Enhver mpath-codec-type kan kodes som nyttelast i en kontrollmelding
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

`ControlMsg { kind, req_id, payload }` er den eneste konvolutten på tråden. Kodes som `[u16 kind | u32 req_id | varint lengde | payload]`, maksimal nyttelast er `MAX_MSG_PAYLOAD` (64 KiB), og overskridelse returnerer en feil.

`new(kind, req_id, payload)` konstruerer en melding; `in_namespace(&RangeInclusive<u16>)` avgjør om `kind` ligger i det angitte navnerommet.

### Navnerom

| Konstant        | Intervall       | Formål                                                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sesjonshåndtrykk og forhandling av flerbanemetadata                       |
| `NS_PUNCH`      | 0x0100..=0x01FF | Utveksling av hulltakingskonfigurasjon og koordinering av samtidig åpning |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Flerports hulltaking for konisk NAT                                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Trinnprediksjon og portskanning for symmetrisk NAT                        |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP samtidig åpning                                                       |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Egendefinerte applikasjonsutvidelser                                      |

### `PeerEndpoint` og `EndpointKind`

`EndpointKind` er `Direct`, `Relay`, `Ssh` eller `Custom(u8)`, og angir det underliggende nettverket som kontrollkanalen startes over. `PeerEndpoint { kind, addr }` lagrer ugjennomsiktige adressebyte; `new(kind, addr)`, `direct`, `relay`, `ssh` brukes til konstruksjon; maksimal adresselengde er `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

En etablert kontrollkanal trenger bare å implementere fire asynkrone metoder:

- `remote_endpoint()`: motpartens adresse.
- `send(&ControlMsg)`: sender én melding.
- `recv()`: mottar neste melding; når kanalen er lukket, returneres `Closed`.
- `close()`: lukker kanalen.

Den returnerte future har ingen `Send`-begrensning, og tråd-per-kjerne-modellen kan brukes direkte.

### Koding og dekoding av nyttelast

- `encode_payload_vec(value)`: koder direkte på heapen og unngår en midlertidig buffer.
- `decode_payload::<T>(payload)`: dekoder hele nyttelasten og avviser etterfølgende byte.

### Feil

`Error` dekker kodekfeil `Codec`, I/O-feil `Io`, egendefinert feil `Custom`, lukket kanal `Closed`, lengdeoverskridelse `TooLarge`, meldingstypeavvik `UnexpectedKind { expected, got }` og tidsavbrudd `Timeout`.
