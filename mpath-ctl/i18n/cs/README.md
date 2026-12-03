# Oddělené zprávy řídicí roviny

Definuje spuštění řídicí roviny a abstrakci signalizačního kanálu. Vyšší vrstva pouze odesílá a přijímá obálky `ControlMsg` a adresy `PeerEndpoint` a nemusí rozumět NAT, prorážení ani typům datové roviny; při výměně podkladu za SSH, relay nebo vlastní přenos zůstává kód protokolové vrstvy beze změny.

Zprávy se směrují podle jmenného prostoru, do něhož `kind` náleží, a požadavky s odpověďmi se párují pomocí `req_id`; payload může nést libovolný typ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Použití a rozhraní

```rust
//! Ukázka výměny ControlMsg mezi dvěma paměťovými řídicími kanály včetně kódování a dekódování koncových bodů a payloadu.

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

// Waker bez operace: future paměťového kanálu je vždy okamžitě připravena
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: prázdná implementace vtable nedereferencuje ukazatel data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Paměťový kanál se nikdy nepozastaví"),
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

  // Libovolný typ mpath-codec lze zakódovat jako payload řídicí zprávy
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

`ControlMsg { kind, req_id, payload }` je jediná obálka na drátě. Kóduje se jako `[u16 kind | u32 req_id | varint délka | payload]`, maximální velikost payloadu je `MAX_MSG_PAYLOAD` (64 KiB), při překročení se vrací chyba.

`new(kind, req_id, payload)` vytváří zprávu; `in_namespace(&RangeInclusive<u16>)` určuje, zda `kind` spadá do zadaného jmenného prostoru.

### Jmenné prostory

| Konstanta       | Rozsah          | Účel                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Navázání relace a vyjednání metadat vícecestného přenosu      |
| `NS_PUNCH`      | 0x0100..=0x01FF | Výměna konfigurace prorážení a koordinace současného otevření |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Víceportové prorážení přes kuželový NAT                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predikce kroků a skenování portů u symetrického NAT           |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Simultánní otevření TCP                                       |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Vlastní rozšíření aplikace                                    |

### `PeerEndpoint` a `EndpointKind`

`EndpointKind` nabývá hodnot `Direct`, `Relay`, `Ssh` nebo `Custom(u8)` a označuje podkladovou síť pro spuštění řídicího kanálu. `PeerEndpoint { kind, addr }` uchovává neprůhledné bajty adresy; ke konstrukci slouží `new(kind, addr)`, `direct`, `relay`, `ssh`; maximální délka adresy je `MAX_ENDPOINT_LEN` (1024 bajtů).

### `ControlChannel`

Navázaný řídicí kanál musí implementovat pouze čtyři asynchronní metody:

- `remote_endpoint()`: adresa protistrany.
- `send(&ControlMsg)`: odešle jednu zprávu.
- `recv()`: přijme další zprávu; při zavření kanálu vrací `Closed`.
- `close()`: zavře kanál.

Vracené future nemají omezení `Send`, model vlákna na jádro je lze použít přímo.

### Kódování a dekódování payloadu

- `encode_payload_vec(value)`: kóduje přímo na haldě a ušetří dočasný buffer.
- `decode_payload::<T>(payload)`: dekóduje celý payload a odmítne přebytečné bajty na konci.

### Chyby

`Error` pokrývá chyby kódování `Codec`, chyby I/O `Io`, vlastní chyby `Custom`, zavření kanálu `Closed`, překročení délky `TooLarge`, nesoulad typu zprávy `UnexpectedKind { expected, got }` a časový limit `Timeout`.
