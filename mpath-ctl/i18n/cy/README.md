# Negesau Plân Rheoli Dadgysylltiedig

Diffinnir hychwyn y plân rheoli a chysyniad llwybr signalu. Mae'r haen uwch yn aned a'n derbyn ceffylau `ControlMsg` ac cyfeiriadau `PeerEndpoint` yn unig, heb orfod deall NAT, pontio, na math o bôn data; wrth newid y haen isaf i SSH, relais, neu gludwaith addasol, nid yw cod haen y brotocol yn newid.

Caiff negeseuon eu cyfeirio yn ôl yr enw-ofod y mae `kind` yn perthyn iddo, a defnyddir `req_id` i gysylltu ceisiadau ag ymatebion; gall y llwyth gynnwys unrhyw fath [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Defnydd a Rhyngwyneb

```rust
//! Dangos dwy llwybr rheoli mewn cof yn newid ControlMsg, ac yn codio a dadgodi pwyntiau terfyn a llwythau.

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

// Waker diweithrediad: mae'r future ar y llwybr mewn cof bob amser yn barod ar unwaith
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // DIHOF: ni fydd vtable gweithrediad gwag yn datgolyndy pwyntydd `data`
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Ni fydd llwybr mewn cof yn cael ei hangu"),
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

  // Gall unrhyw fath mpath-codec gael ei chodio fel llwyth neges rheoli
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

Mae `ControlMsg { kind, req_id, payload }` yn yr unig gweffyl ar-wyr. Codir fel `[u16 kind | u32 req_id | varint hyd | payload]`, terfyn uchaf y llwyth `MAX_MSG_PAYLOAD` (64 KiB); caiff gwall ei ddychwelyd os oes gormod.

Mae `new(kind, req_id, payload)` yn llunio neges; mae `in_namespace(&RangeInclusive<u16>)` yn penderfynu a yw `kind` o fewn yr enw-ofod penodedig.

### Enw-spas

| Cysonyn         | Amrediad        | Pwrpas                                                  |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Llaw-ffirio sesiwn a chyfarchyd metadata llwybr lluosog |
| `NS_PUNCH`      | 0x0100..=0x01FF | Newid gosodiadau pontio a chydlyniad agor cydamserol    |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Pontio lluosog borthelau NAT conig                      |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Rhagweld cam-sgôl NAT cyfochrog a swipo borthelau       |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Agor cydamserol TCP                                     |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Estyniad addasol ap                                     |

### `PeerEndpoint` a `EndpointKind`

Mae `EndpointKind` yn `Direct`, `Relay`, `Ssh` neu `Custom(u8)`, gan dyna'r rhwydwaith sylfaenol ar gyfer hychwyn llwybr rheoli. Mae `PeerEndpoint { kind, addr }` yn cadw bytiau cyfeiriant anwediadwy; mae `new(kind, addr)`, `direct`, `relay`, `ssh` ar gyfer adeiladu; terfyn uchaf cyfeiriant `MAX_ENDPOINT_LEN` (1024 byt).

### `ControlChannel`

Mae angen i llwybr rheoli a sefydlwydd ond weithredu pedwar dull asyncron:

- `remote_endpoint()`: cyfeiriant yr all-ben.
- `send(&ControlMsg)`: anfon neges.
- `recv()`: derbyn y neges nesaf; dychwela `Closed` pan fo'r llwybr yn cael ei gau.
- `close()`: cau'r llwybr.

Nid yw'r future a ddychwelir yn cael ymdawedd `Send`; gellir defnyddio model gref-ner yn uniongyrchol.

### Codio a Dadgodi Llwyth

- `encode_payload_vec(value)`: codio ar y bin yn uniongyrchol, hebrwydd byfyn dros dro.
- `decode_payload::<T>(payload)`: dadgodi llwyth cyflawn, gwrthod bytiau diol.

### Gwallau

Mae `Error` yn cwmpasu gwallau codio/dadgodi `Codec`, gwallau I/O `Io`, gwall addasol `Custom`, cau llwybr `Closed`, hyd dros terfyn `TooLarge`, math neges annisgyffredin `UnexpectedKind { expected, got }` a throsgynnydd `Timeout`.
