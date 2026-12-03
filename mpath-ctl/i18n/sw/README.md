# Ujumbe wa tabaka la udhibiti uliotenganishwa

Inafafanua uondoaji wa kituo cha kuanzisha na kuashiria cha tabaka la udhibiti. Tabaka la juu hutuma na kupokea tu bahasha za `ControlMsg` na anwani za `PeerEndpoint`, haihitaji kujua NAT, utobozaji au aina za tabaka la data; kubadilisha tabaka la chini kuwa SSH, relay au usafirishaji maalum, msimbo wa tabaka la itifaki haubadiliki.

Ujumbe huelekezwa kwa nafasi ya majina inayomilikiwa na `kind`, na `req_id` huunganisha ombi na jibu; mzigo unaweza kubeba aina yoyote ya [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Matumizi na kiolesura

```rust
//! Onyesha njia mbili za udhibiti za kumbukumbu zikibadilishana ControlMsg, na kusimba na kusimbua ncha na mzigo.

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

// waker isiyofanya kazi: future ya njia ya kumbukumbu huwa tayari mara moja kila wakati.
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable ya utekelezaji tupu haitafanya dereference ya pointer ya data.
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Njia ya kumbukumbu haitakwama"),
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

  // Aina yoyote ya mpath-codec inaweza kusimbwa kama mzigo wa ujumbe wa udhibiti.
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

`ControlMsg { kind, req_id, payload }` ni bahasha pekee ya mtandao. Husimbwa kama `[u16 kind | u32 req_id | varint urefu | payload]`, kikomo cha mzigo ni `MAX_MSG_PAYLOAD` (64 KiB), kikizidi hurejesha hitilafu.

`new(kind, req_id, payload)` huunda ujumbe; `in_namespace(&RangeInclusive<u16>)` huamua kama `kind` iko katika nafasi ya majina iliyobainishwa.

### Nafasi ya majina

| Kianzio         | Masafa          | Matumizi                                                                      |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Handshake ya kikao na majadiliano ya metadata ya njia nyingi                  |
| `NS_PUNCH`      | 0x0100..=0x01FF | Ubadilishanaji wa usanidi wa utobozaji na uratibu wa ufunguzi wa wakati mmoja |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Utobozaji wa bandari nyingi za NAT ya koni                                    |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Utabiri wa hatua za NAT linganifu na uchanganuzi wa bandari                   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Ufunguzi wa wakati mmoja wa TCP                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Upanuzi maalum wa programu                                                    |

### `PeerEndpoint` na `EndpointKind`

`EndpointKind` ni `Direct`, `Relay`, `Ssh` au `Custom(u8)`, inawakilisha mtandao wa msingi wa kituo cha udhibiti cha kuanzisha. `PeerEndpoint { kind, addr }` huhifadhi baiti za anwani zisizo wazi, `new(kind, addr)`, `direct`, `relay`, `ssh` hutumika kuunda; kikomo cha anwani ni `MAX_ENDPOINT_LEN` (1024 baiti).

### `ControlChannel`

Kituo cha udhibiti kilichoanzishwa kinahitaji tu kutekeleza mbinu nne za async:

- `remote_endpoint()`: Anwani ya upande wa pili.
- `send(&ControlMsg)`: Tuma ujumbe mmoja.
- `recv()`: Pokea ujumbe unaofuata, kituo kikifungwa hurejesha `Closed`.
- `close()`: Funga kituo.

Future inayorejeshwa haina kizuizi cha `Send`, modeli ya uzi kwa kila kiini inaweza kutumika moja kwa moja.

### Usimbaji na usimbuaji wa mzigo

- `encode_payload_vec(value)`: Simba moja kwa moja kwenye heap, epuka bafa ya muda.
- `decode_payload::<T>(payload)`: Simbua mzigo kamili, kataa baiti zinazofuata.

### Hitilafu

`Error` inajumuisha hitilafu za usimbaji na usimbuaji `Codec`, hitilafu za I/O `Io`, hitilafu maalum `Custom`, kituo kufungwa `Closed`, urefu kuzidi kikomo `TooLarge`, aina ya ujumbe kutolingana `UnexpectedKind { expected, got }` na muda kuisha `Timeout`.
