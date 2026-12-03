# Teachdaireachdan plàna-smachd dì-cheangailte

Tha seo a’ mìneachadh eas-tharraingean airson toiseachadh plàna-smachd is seanalan comharrachaidh. Chan eil aig an ìre as àirde ach pacaidean `ControlMsg` is seòlaidhean `PeerEndpoint` a chur ’s fhaighinn, gun fheum fios a bhith aice air NAT, tolladh no seòrsaichean plàna-dàta; nuair a thèid SSH, relay no giùlan gnàthaichte a chur an àite na h-ìre bunaitiche, chan atharraich còd ìre a’ phròtacail.

Thèid teachdaireachdan an stiùireadh a-rèir an àite-ainm sa bheil `kind`, agus cleachdar `req_id` gus iarrtasan is freagairtean a cheangal ri chèile; faodaidh an luchd-dàta seòrsa sam bith de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) a ghiùlan.

## Cleachdadh is eadar-aghaidhean

```rust
//! A’ taisbeanadh dà sheanal smachd ann an cuimhne a’ malairt ControlMsg, agus a’ còdachadh is a’ dì-chòdachadh puingean-crìche is luchdan-dàta.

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

// dùisgear gun ghnìomh: bidh future an t-seanail chuimhne deiseil sa bhad an-còmhnaidh
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: cha dèid pointer data a dhì-chuimhneachadh le vtable a’ chuir an gnìomh fhalaimh
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("cha tèid an seanal cuimhne a chur air dàil"),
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

  // Faodar seòrsa sam bith de mpath-codec a chòdachadh mar luchd-dàta teachdaireachd smachd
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

Is e `ControlMsg { kind, req_id, payload }` an aon phasgan air an loidhne. Thèid a chòdachadh mar `[u16 kind | u32 req_id | fad varint | payload]`; is e `MAX_MSG_PAYLOAD` (64 KiB) àrd-chrìoch an luchd-dàta, agus tillidh mearachd ma thèid thairis oirre.

Cruthaichidh `new(kind, req_id, payload)` teachdaireachd; dearbhaidh `in_namespace(&RangeInclusive<u16>)` a bheil `kind` anns an àite-ainm sònraichte.

### Àitean-ainm

| Cunbhalach      | Raon            | Feum                                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | crathadh-làimhe seisein is barganachadh meata-dàta ioma-shlighe               |
| `NS_PUNCH`      | 0x0100..=0x01FF | malairt rèiteachaidhean tollaidh is co-òrdanachadh air fosgladh aig an aon àm |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | tolladh ioma-phuirt air NAT cònach                                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | ro-mholadh ceumnaidh is sganadh puirt air NAT siméadrach                      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | fosgladh TCP aig an aon àm                                                    |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | leudachain gnàthaichte aig aplacaidean                                        |

### `PeerEndpoint` agus `EndpointKind`

Is e `Direct`, `Relay`, `Ssh` no `Custom(u8)` na luachan aig `EndpointKind`, a’ comharrachadh an lìonra bhunaitheach a thathas a’ cleachdadh gus an seanal smachd a thòiseachadh. Tha `PeerEndpoint { kind, addr }` a’ cumail baidhtean seòlaidh neo-shoilleir, agus cleachdar `new(kind, addr)`, `direct`, `relay` agus `ssh` airson a thogail; is e `MAX_ENDPOINT_LEN` (1024 baidht) àrd-chrìoch an t-seòlaidh.

### `ControlChannel`

Chan eil ri dhèanamh aig seanal smachd stèidhichte ach ceithir dòighean a-sioncronaichte a chur an gnìomh:

- `remote_endpoint()`: seòladh an taobh eile.
- `send(&ControlMsg)`: cuir teachdaireachd.
- `recv()`: faigh an ath theachdaireachd, agus till `Closed` nuair a dhùineas an seanal.
- `close()`: dùin an seanal.

Chan eil ceangal `Send` air an future a thèid a thilleadh, agus faodar a chleachdadh gu dìreach ann am modail snàithlean airson gach cridhe.

### Còdachadh is dì-chòdachadh luchd-dàta

- `encode_payload_vec(value)`: còdaich dìreach air an heap, gun fheum air bufair sealach.
- `decode_payload::<T>(payload)`: dì-chòdaich an luchd-dàta gu lèir, agus diùlt baidhtean a leanas.

### Mearachdan

Còmhdaichidh `Error` mearachdan còdachaidh is dì-chòdachaidh `Codec`, mearachdan I/O `Io`, mearachdan gnàthaichte `Custom`, seanal dùinte `Closed`, fad thairis air a’ chrìoch `TooLarge`, seòrsa teachdaireachd nach freagair `UnexpectedKind { expected, got }` agus crìoch-ùine `Timeout`.
