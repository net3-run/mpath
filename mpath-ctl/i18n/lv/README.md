# Dekuplēti vadības plaknes ziņojumi

Definē vadības plaknes iedarbināšanas un signalizācijas kanālu abstrakciju. Augšējais slānis tikai sūta un saņem `ControlMsg` aploksnes un `PeerEndpoint` adreses, un tam nav jāzina NAT, caurumošanu vai datu plaknes tipus; nomainot apakšslāni uz SSH, starpnieku vai pielāgotu transportu, protokola slāņa kods nemainās.

Ziņojumi tiek maršrutēti pēc nosaukumtelpas, kurai pieder `kind`, un ar `req_id` tiek saistīti pieprasījumi ar atbildēm; lietderīgā slodze var saturēt jebkuru [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tipu.

## Lietošana un saskarne

```rust
//! Demonstrē divu atmiņas vadības kanālu apmaiņu ar ControlMsg un kodē/atkodē galapunktus un lietderīgo slodzi.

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

// Bezoperācijas waker: atmiņas kanāla future vienmēr ir uzreiz gatavs
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: tukšas implementācijas vtable neveiks data rādītāja dereferencēšanu
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Atmiņas kanāls nepaliks gaidīšanas stāvoklī"),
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

  // Jebkuru mpath-codec tipu var kodēt kā vadības ziņojuma lietderīgo slodzi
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

`ControlMsg { kind, req_id, payload }` ir vienīgā tīkla aploksne. Tiek kodēts kā `[u16 kind | u32 req_id | varint garums | payload]`, lietderīgās slodzes augšējā robeža ir `MAX_MSG_PAYLOAD` (64 KiB), un, to pārsniedzot, tiek atgriezta kļūda.

`new(kind, req_id, payload)` konstruē ziņojumu; `in_namespace(&RangeInclusive<u16>)` nosaka, vai `kind` atrodas norādītajā nosaukumtelpā.

### Nosaukumtelpas

| Konstante       | Intervāls       | Pielietojums                                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sesijas rokasspiediens un daudzceļu metadatu saskaņošana                    |
| `NS_PUNCH`      | 0x0100..=0x01FF | Caurumošanas konfigurācijas apmaiņa un vienlaicīgas atvēršanas koordinēšana |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konusveida NAT vairāku portu caurumošana                                    |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simetriska NAT soļu prognozēšana un portu skenēšana                         |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP vienlaicīga atvēršana                                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Lietojumprogrammas pielāgoti paplašinājumi                                  |

### `PeerEndpoint` un `EndpointKind`

`EndpointKind` ir `Direct`, `Relay`, `Ssh` vai `Custom(u8)`, un tas apzīmē apakšējo tīklu, kurā tiek iedarbināts vadības kanāls. `PeerEndpoint { kind, addr }` glabā necaurspīdīgus adreses baitus; `new(kind, addr)`, `direct`, `relay`, `ssh` kalpo konstruēšanai; adreses maksimālais garums ir `MAX_ENDPOINT_LEN` (1024 baiti).

### `ControlChannel`

Izveidotam vadības kanālam ir jāimplementē tikai četras asinhronas metodes:

- `remote_endpoint()`: pretējā gala adrese.
- `send(&ControlMsg)`: nosūta vienu ziņojumu.
- `recv()`: saņem nākamo ziņojumu, un, kad kanāls ir aizvērts, atgriež `Closed`.
- `close()`: aizver kanālu.

Atgrieztajai future nav `Send` ierobežojuma, tāpēc modelis ar vienu pavedienu uz kodolu to var izmantot tieši.

### Lietderīgās slodzes kodēšana un atkodēšana

- `encode_payload_vec(value)`: kodē tieši uz kaudzes, izlaižot pagaidu buferi.
- `decode_payload::<T>(payload)`: atkodē visu lietderīgo slodzi un noraida beigu baitus.

### Kļūdas

`Error` aptver kodēšanas/atkodēšanas kļūdu `Codec`, I/O kļūdu `Io`, pielāgotu kļūdu `Custom`, kanāla aizvēršanu `Closed`, garuma pārsniegšanu `TooLarge`, neatbilstošu ziņojuma tipu `UnexpectedKind { expected, got }` un taimautu `Timeout`.
