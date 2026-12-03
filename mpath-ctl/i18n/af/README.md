# Ontkoppelde beheervlak-boodskappe

Definieer die abstraksie vir beheervlak-opstart en seinkanaal. Die bo-laag stuur en ontvang slegs `ControlMsg`-enveloppe en `PeerEndpoint`-adresse sonder om NAT, gateboring of data-vlak-tipes te hoef te ken; wanneer die onderliggende laag met SSH, relay of 'n aangepaste oordrag vervang word, bly die protokol-laag kode ongewysig.

Boodskappe word geroteer volgens die naamruimte waartoe hul `kind` behoort, en `req_id` koppel aanvrae aan antwoorde; die payload kan enige [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-tipe dra.

## Gebruik en koppelvlak

```rust
//! Demonstreer hoe twee geheuebeheerkanaals ControlMsg's uitruil en eindpunte en payloads kodeer en ontkodeer.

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

// No-op waker: die future van 'n geheuekanaal is altyd onmiddellik gereed
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // VEILIGHEID: 'n leë vtable-implementasie sal nie die data-wysenaar ontdoepel nie
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Geheuekanaal sal nie ophang nie"),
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

  // Enige mpath-codec-tipe kan as beheerboodskap-payload gekodeer word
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

`ControlMsg { kind, req_id, payload }` is die enigste op-die-draad-envelope. Gekodeer as `[u16 kind | u32 req_id | varint-lengte | payload]`; payload-kapping `MAX_MSG_PAYLOAD` (64 KiB), oor die limiet gee 'n fout terug.

`new(kind, req_id, payload)` konstrueer 'n boodskap; `in_namespace(&RangeInclusive<u16>)` bepaal of `kind` binne die gespesifiseerde naamruimte val.

### Naamruimtes

| Konstante       | Interval        | Doel                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sessie-handdruk en multi-pad-metadata-onderhandeling     |
| `NS_PUNCH`      | 0x0100..=0x01FF | Gateboring-opstellingruil en gelyktydig open-kordinering |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Koniename NAT multi-poort gateboring                     |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simmetriese NAT stapvoetvoorspelling en poortskandering  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP gelyktydig open                                      |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Toepassing-gebruikersaangepaste uitbreiding              |

### `PeerEndpoint` en `EndpointKind`

`EndpointKind` is `Direct`, `Relay`, `Ssh` of `Custom(u8)` en verteenwoordig die onderliggende netwerk vir beheerkanaal-opstart. `PeerEndpoint { kind, addr }` stoor ontransparante adresbyte; `new(kind, addr)`, `direct`, `relay`, `ssh` word vir konstruksie gebruik; adreslimiet `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Die bestaande beheerkanaal hoef slegs vier asinkrone metodes te implementeer:

- `remote_endpoint()`: teenoorslagendpunt-adres.
- `send(&ControlMsg)`: stuur 'n boodskap.
- `recv()`: ontvang die volgende boodskap; gee `Closed` terug wanneer die kanaal toegemaak is.
- `close()`: maak die kanaal toe.

Die teruggegewe future dra geen `Send`-beperking nie; 'n thread-per-kern-model kan dit direk gebruik.

### Payload-kodeering en -ontkoding

- `encode_payload_vec(value)`: kodeer direk op die hoop, vermy 'n tydelike buffer.
- `decode_payload::<T>(payload)`: ontkodeer die volledige payload, herwerp nawerkende byte.

### Foute

`Error` dek kodeer/ontkoder-foute `Codec`, I/O-foute `Io`, aangepaste foute `Custom`, kanaal-toemaak `Closed`, lengte-oorlimiet `TooLarge`, boodskap-tipe-nietoenkoms `UnexpectedKind { expected, got }` en tyd-uit `Timeout`.
