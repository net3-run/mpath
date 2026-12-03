# Peyamên navbera kontrolê ya ji hev veqetandî

Abstraksiyona destpêkbûna navbera kontrolê û kanala sînyalê diyar dike. Qatên jorîn tenê korekên `ControlMsg` û navnîşanên `PeerEndpoint` dişin û digirin; ne hewce ye bibe aşna NAT, qutandina qutiyê an jî cureyî navbera daneyan. Dema qatê binîn veguherîna SSH, navgah an veguhastina xwerawîst be, koda qata protokolê nayê guherandin.

Peyam li gorî navêrêyî ya `kind` tê rêkirin, bi `req_id` daxwaz û bersiv tê girêdan; bar dikare her cureyî [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) hilgire.

## Bikaranîn û Navber

```rust
//! Nîşandana du kanala kontrolê ya bîrxanê ya ku `ControlMsg` diguherînin, û navnîşan û barê kod/şifreyekînin.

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

// Wakerê bêkariyê: futureyê kanala bîrxanê her dem di awayekî lêketî de amade ye
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // EWLEHÎ: vtable ya implementasyona vala nîşana `data` referans nake
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Kanala bîrxanê tu caran naperse"),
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

  // Her cureyî mpath-codec dikare wek barê peyamê kontrolê were kodkirin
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

`ControlMsg { kind, req_id, payload }` koreka tenê ya ser-navberê ye. Wek `[u16 kind | u32 req_id | dirêjahiya varint | payload]` tê kodkirin, sînorê jorîn ê barê `MAX_MSG_PAYLOAD` (64 KiB); derbasbûna wê çewtiyê vedigere.

`new(kind, req_id, payload)` peyamê ava dike; `in_namespace(&RangeInclusive<u16>)` texmînkirina ka `kind` di navêrêyî diyarkirî de ye an na.

### Navêrêyî

| Constant        | Navber          | Armanc                                                                  |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Destgirtina seansê û danûbêjîna meta-daneyên rêça pir                   |
| `NS_PUNCH`      | 0x0100..=0x01FF | Guherandina sêwirana qutandina qutiyê û koordînasîna vekirina heman-dem |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Qutandina qutiyê ya portên pir li NAT-a konî                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Texmînkirina gavên û skanandina portan li NAT-a simetrîk                |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Vekirina TCP ya heman-dem                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Firehkirina xwerawîst a serlêdanê                                       |

### `PeerEndpoint` û `EndpointKind`

`EndpointKind` an `Direct`, `Relay`, `Ssh` an `Custom(u8)` e, ku tora binîn a destpêkbûna kanala kontrolê nîşan dike. `PeerEndpoint { kind, addr }` byteyên navnîşanê yên na-xuya diparêze; `new(kind, addr)`, `direct`, `relay`, `ssh` ji bo avakirinê têne bikaranîn; sînorê navnîşanê `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Kanala kontrolê ya danî standinê tenê pêdivî ye çar rêbazên asînkron bêne sepandin:

- `remote_endpoint()`: Navnîşana hîna alî.
- `send(&ControlMsg)`: Şandina peyamekê.
- `recv()`: Wergirtina peyama din, dema kanal bigire `Closed` vedigere.
- `close()`: Girtina kanala.

Futureyê ya vegerandî sînora `Send` nîne, modelê her-lêçik-her-ker dikare rasterast bi kar bîne.

### Kodkirin û şifreyekirina barê

- `encode_payload_vec(value)`: Rasterast li ser heapê kod dike, bufferê demkî jê tê bêt.
- `decode_payload::<T>(payload)`: Barê tevahî şifreyekî dike, byteyên paşve red dike.

### Çewtî

`Error` çewtiyên kodkirinê/şifreyekirinê `Codec`, çewtiya I/O `Io`, çewtiya xwerawîst `Custom`, girtina kanala `Closed`, derbasbûna sînorê dirêjahiyê `TooLarge`, ne-guncana cureyî peyamê `UnexpectedKind { expected, got }` û derbasbûna demê `Timeout` dagihîne.
