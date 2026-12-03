# Teachtaireachtaí plána rialaithe dícheangailte

Sainmhínítear abstracht do chainéil tosaithe agus chomharthaíochta an phlána rialaithe. Ní sheolann agus ní fhaigheann an ciseal uachtarach ach clúdach `ControlMsg` agus seolta `PeerEndpoint`; ní gá dó eolas a bheith aige faoi NAT, faoi pholladh nó faoi chineálacha an phlána sonraí; nuair a chuirtear SSH, athsheachadta nó iompar saincheaptha in ionad an chisil íochtair, ní athraíonn cód an chisil phrótacail.

Routáiltear teachtaireachtaí de réir an spásaimn a bhaineann le `kind`, agus nascann `req_id` iarrataí le freagraí; is féidir le haon chineál [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) a iompar sa phálasta.

## Úsáid agus comhéadan

```rust
//! Léiríonn sé dhá chainéal rialaithe chuimhne ag malartú ControlMsg, agus ag ionchódú agus ag díchódú críochphointí agus pálasta.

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

// Waker gan oibríocht: bíonn future an chainéil chuimhne réidh láithreach i gcónaí
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ní dhéanann vtable de chur i bhfeidhm folamh díthagairt ar an pointeoir data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Ní rachaidh cainéal cuimhne ar fionraí"),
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

  // Is féidir aon chineál mpath-codec a ionchódú mar phálasta teachtaireachta rialaithe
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

Is é `ControlMsg { kind, req_id, payload }` an t-aon chlúdach sreinge. Ionchódaítear é mar `[u16 kind | u32 req_id | varint fad | payload]`; is é `MAX_MSG_PAYLOAD` (64 KiB) an teorainn ar an bpálasta, agus filleann earráid má sháraítear an teorainn sin.

Cruthaíonn `new(kind, req_id, payload)` teachtaireacht; cinneann `in_namespace(&RangeInclusive<u16>)` an dtagann `kind` laistigh den spásainm sonraithe.

### Spásainmneacha

| Tairiseach      | Raon            | Úsáid                                                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Croitheadh lámh seisiúin agus idirbheartaíocht meiteashonraí ilbhealaigh |
| `NS_PUNCH`      | 0x0100..=0x01FF | Malartú cumraíochta pollta agus comhordú oscailte comhuaineach           |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Polladh ilphort le NAT cónach                                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Réamhinsint chéime agus scanadh calafoirt le NAT siméadrach              |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Oscailt chomhuaineach TCP                                                |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Síneadh saincheaptha feidhmchláir                                        |

### `PeerEndpoint` agus `EndpointKind`

Is é `EndpointKind` ná `Direct`, `Relay`, `Ssh` nó `Custom(u8)`, a léiríonn an líonra íochtair a thosaíonn cainéal rialaithe. Stórálann `PeerEndpoint { kind, addr }` bearta seolta teimhneacha; úsáidtear `new(kind, addr)`, `direct`, `relay`, `ssh` chun iad a chruthú; is é `MAX_ENDPOINT_LEN` (1024 beart) an teorainn ar an seoladh.

### `ControlChannel`

Ní gá do chainéal rialaithe bunaithe ach ceithre mhodh asincrónacha a chur i bhfeidhm:

- `remote_endpoint()`: seoladh an phiar.
- `send(&ControlMsg)`: seol teachtaireacht amháin.
- `recv()`: faigh an chéad teachtaireacht eile; filleann sé `Closed` nuair a dhúntar an cainéal.
- `close()`: dún an cainéal.

Ní bhíonn srian `Send` ar an future a fhillear, agus is féidir é a úsáid go díreach sa mhúnla snáithe in aghaidh an chroí.

### Ionchódú agus díchódú pálasta

- `encode_payload_vec(value)`: ionchódaítear go díreach ar an gcarn, rud a sheachnaíonn maolán sealadach.
- `decode_payload::<T>(payload)`: díchódaigh an pálasta iomlán, agus diúltaítear do bhearta fágtha ag an deireadh.

### Earráidí

Clúdaíonn `Error` earráidí ionchódaithe/díchódaithe `Codec`, earráidí I/O `Io`, earráid shaincheaptha `Custom`, cainéal dúnta `Closed`, fad thar theorainn `TooLarge`, cineál teachtaireachta mímheaitseála `UnexpectedKind { expected, got }` agus amú `Timeout`.
