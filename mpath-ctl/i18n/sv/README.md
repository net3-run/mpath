# Dekopplade kontrollplansmeddelanden

Definierar abstraktionen för kontrollplansstart och signaleringskanaler. Överliggande lager skickar och mottar enbart `ControlMsg`-konvolut och `PeerEndpoint`-adresser utan att behöva känna till NAT, portslamning eller dataplantyp; när underlaget byts ut mot SSH, relay eller anpassad transport förblir protokollkoden oförändrad.

Meddelanden riktas efter `kind`-namespace, och `req_id` kopplar samman begäran med svaret; lasten kan bära godtyckliga [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) typer.

## Användning och gränssnitt

```rust
//! Demonstrerar hur två inminneskontrollkanaler utbyter ControlMsg samt kodar och avkodar slutpunkter och last.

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

// No-op waker: inminneskanalens future är alltid omedelbart redo
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: den tomma implementeringens vtabell upplöser inte data-peken
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("inminneskanaler pausar aldrig"),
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

  // Godtyckliga mpath-codec-typer kan kodas som kontrollmeddelandelast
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

`ControlMsg { kind, req_id, payload }` är det enda konvolutet på ledningen. Kodning: `[u16 kind | u32 req_id | varint längd | payload]`, lastgränsen är `MAX_MSG_PAYLOAD` (64 KiB), överskridande ger fel.

`new(kind, req_id, payload)` bygger meddelandet; `in_namespace(&RangeInclusive<u16>)` avgör om `kind` tillhör det angivna namespace.

### Namespaces

| Konstant        | Intervall       | Syfte                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sessionshändskak och multipath-metadataförhandling           |
| `NS_PUNCH`      | 0x0100..=0x01FF | Portslamningskonfiguration och samtidig öppningskoordinering |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konisk NAT, multiportslamning                                |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Symmetrisk NAT, stegförutsägning och portskanning            |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP samtidig öppning                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Applikationsspecifika extensioner                            |

### `PeerEndpoint` och `EndpointKind`

`EndpointKind` är `Direct`, `Relay`, `Ssh` eller `Custom(u8)` och anger det underliggande nätverket för att starta kontrollkanalen. `PeerEndpoint { kind, addr }` lagrar opaka adressbyte; `new(kind, addr)`, `direct`, `relay`, `ssh` används för konstruktion; adressgränsen är `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Ett upprättad kontrollkanal behöver endast implementera fyra asynkrona metoder:

- `remote_endpoint()`: motpartens adress.
- `send(&ControlMsg)`: skickar ett meddelande.
- `recv()`: mottar nästa meddelande, returnerar `Closed` när kanalen stängts.
- `close()`: stänger kanalen.

Returnerade futures har ingen `Send`-begränsning; en en-tråd-per-kärna-modell kan användas direkt.

### Kodning/avkodning av last

- `encode_payload_vec(value)`: kodar direkt på dyn, undviker tillfällig buffert.
- `decode_payload::<T>(payload)`: avkodar den kompletta lasten, avvisar efterföljande byte.

### Fel

`Error` täcker kodnings/avkodningsfel `Codec`, I/O-fel `Io`, anpassade fel `Custom`, stängd kanal `Closed`, längdöverskridande `TooLarge`, fel meddelandestyp `UnexpectedKind { expected, got }` och timeout `Timeout`.
