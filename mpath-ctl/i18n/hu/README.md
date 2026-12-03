# Dekapcsolt vezérsík-üzenetek

Meghatározza a vezérsík indítási és jelzési csatornaabsztrakcióját. A felső réteg csak `ControlMsg` borítékokat és `PeerEndpoint` címeket küld és fogad, nem kell ismernie a NAT-ot, a lyukfúrást vagy az adatsík típusait; ha az alsó réteget SSH-ra, relay-re vagy egyéni átvitelre cseréljük, a protokollréteg kódja változatlan marad.

A `kind` névterének megfelelően irányítja az üzeneteket, a `req_id`-vel társítja a kéréseket és a válaszokat; a hasznos teher bármilyen [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) típust hordozhat.

## Használat és interfész

```rust
//! Két memóriabeli vezérlőcsatorna ControlMsg-cseréjét mutatja be, valamint a végpontok és a hasznos teher kódolását/dekódolását.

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

// Művelet nélküli waker: a memóriabeli csatornák future-je mindig azonnal kész
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Az üres implementációjú vtable nem dereferálja a data mutatót.
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("A memóriabeli csatorna nem függesztődik fel"),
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

  // Bármely mpath-codec típus kódolható vezérlőüzenet hasznos teherként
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

A `ControlMsg { kind, req_id, payload }` az egyetlen átviteli boríték. Kódolása: `[u16 kind | u32 req_id | varint hossz | payload]`, a hasznos teher felső korlátja `MAX_MSG_PAYLOAD` (64 KiB), a korlát túllépése hibát ad vissza.

A `new(kind, req_id, payload)` létrehoz egy üzenetet; az `in_namespace(&RangeInclusive<u16>)` eldönti, hogy a `kind` az adott névtérbe esik-e.

### Névterek

| Konstans        | Tartomány       | Cél                                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Munkamenet-kézfogás és többutas metaadat-egyeztetés                |
| `NS_PUNCH`      | 0x0100..=0x01FF | Lyukfúrási konfiguráció cseréje és szimultán nyitás összehangolása |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Kúpos NAT többportos lyukfúrása                                    |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Szimmetrikus NAT lépés-előrejelzés és portszkennelés               |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP szimultán nyitás                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Alkalmazás egyéni kiterjesztései                                   |

### `PeerEndpoint` és `EndpointKind`

Az `EndpointKind` értéke `Direct`, `Relay`, `Ssh` vagy `Custom(u8)`, és a vezérlőcsatornát indító alsó hálózatot jelöli. A `PeerEndpoint { kind, addr }` átlátszatlan címbájtokat tárol; a `new(kind, addr)`, `direct`, `relay`, `ssh` a létrehozásra szolgálnak; a cím felső korlátja `MAX_ENDPOINT_LEN` (1024 bájt).

### `ControlChannel`

A létrehozott vezérlőcsatornáknak csak négy aszinkron metódust kell megvalósítaniuk:

- `remote_endpoint()`: a távoli fél címe.
- `send(&ControlMsg)`: egy üzenet küldése.
- `recv()`: a következő üzenet fogadása; a csatorna lezárásakor `Closed`-t ad vissza.
- `close()`: a csatorna lezárása.

A visszaadott future nem tartalmaz `Send` megkötést, a thread-per-core modell közvetlenül használhatja.

### Hasznos teher kódolása és dekódolása

- `encode_payload_vec(value)`: közvetlenül a halmon kódol, elkerülve az ideiglenes puffert.
- `decode_payload::<T>(payload)`: a teljes hasznos terhet dekódolja, elutasítja a záró bájtokat.

### Hibák

Az `Error` lefedi a kódolási/dekódolási hibát `Codec`, az I/O hibát `Io`, az egyéni hibát `Custom`, a csatorna lezárását `Closed`, a hossztúllépést `TooLarge`, az üzenettípus eltérését `UnexpectedKind { expected, got }` és az időtúllépést `Timeout`.
