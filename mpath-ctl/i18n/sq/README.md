# Mesazhe të shkëputura të faqes së kontrollit

Përcakton abstraksionin e nisjes së faqes së kontrollit dhe të kanalit të sinjalizimit. Shtresa e sipërme vetëm dërgon dhe merr mbështjellë `ControlMsg` dhe adresa `PeerEndpoint`, pa pasur nevojë të dijë për NAT, perforim ose llojin e faqes së të dhënave; kur shtresa poshtëse zëvendësohet me SSH, relay ose transmetim të personalizuar, kodi i shtresës së protokolit mbetet i pandryshuar.

Mesazhet rrugëzohen sipas hapësirës emërtimore së të cilit i përket `kind`, ndërsa `req_id` lidh kërkesat me përgjigjet; ngarkesa mund të mbajë çdo lloj [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Përdorimi dhe ndërfaqja

```rust
//! Demostron dy kanale kontrolli të memorie që shkëmbejnë ControlMsg, dhe kodojnë/dekodojnë fund-pikat dhe ngarkesat.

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

// Waker pa veprim: future-t e kanalit të memorie janë gjithmonë gati menjëherë
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable e implementimit bosh nuk de-referon treguesin data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Kanali i memorie nuk suspendohet"),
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

  // Çdo lloj mpath-codec mund të kodohet si ngarkesë e mesazhit të kontrollit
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

`ControlMsg { kind, req_id, payload }` është mbështjella e vetme e rrjetit. Kodohet si `[u16 kind | u32 req_id | varint gjatësi | payload]`, kufiri i ngarkesës është `MAX_MSG_PAYLOAD` (64 KiB), tejkalimi kthen gabim.

`new(kind, req_id, payload)` ndërtonte mesazhin; `in_namespace(&RangeInclusive<u16>)` vërteton nëse `kind` bie brenda hapësirës emërtimore të caktuar.

### Hapësirat emërtimore

| Konstantja      | Intervali       | Përdorimi                                                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Dërgesë-merre e sesionit dhe negociimi i metadëtyreve multipath              |
| `NS_PUNCH`      | 0x0100..=0x01FF | Shkëmbimi i konfigurimit të perforimit dhe koordinimi i hapjes së njëkohshme |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perforim multipor i NAT konik                                                |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Parashikim hapash dhe skanimi i porteve për NAT simetrik                     |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Hapje e njëkohshme TCP                                                       |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Zgjerime të personalizuar të aplikacionit                                    |

### `PeerEndpoint` dhe `EndpointKind`

`EndpointKind` është `Direct`, `Relay`, `Ssh` ose `Custom(u8)`, që tregon rrjetin nënshtrues të kanalit të kontrollit. `PeerEndpoint { kind, addr }` ruaj byte-a adrese të paqartë, `new(kind, addr)`, `direct`, `relay`, `ssh` përdoren për ndërtim; kufiri i adresës është `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Kanali i kontrollit i vendosur duhet vetëm të implementojë katër metoda asinkrone:

- `remote_endpoint()`: adresa e palës tjetër.
- `send(&ControlMsg)`: dërgon një mesazh.
- `recv()`: merr mesazhin tjetër, kthen `Closed` kur kanali mbyllet.
- `close()`: mbyll kanalin.

Future-t e kthyera nuk kanë kufizim `Send`, modeli thread-per-core mund të përdoret direkt.

### Kodim/dekodim i ngarkesës

- `encode_payload_vec(value)`: kodon direkt në strehë, duke kursyer buferin e përkohshëm.
- `decode_payload::<T>(payload)`: dekodon ngarkesën e plotë, refuzon byte-at vijuese.

### Gabimet

`Error` përfshin gabimet e kodimit/dekodimit `Codec`, gabime I/O `Io`, gabime të personalizuara `Custom`, mbyllje kanali `Closed`, tejkalim gjatësie `TooLarge`, lloj mesazhi i papritur `UnexpectedKind { expected, got }` dhe kohëzgjatje `Timeout`.
