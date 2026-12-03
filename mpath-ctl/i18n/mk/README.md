# Одвоени пораки на контролното рамно

Дефинирање на стартот на контролното рамно и абстракцијата на сигнален канал. Горните нивоа само испраќаат и примаат `ControlMsg` омотки и `PeerEndpoint` адреси, без да мораат да знаат за NAT, пробување или податочни типови; кога подниот слој ќе се смени во SSH, релай или сопствен пренос, кодот на протоленото ниво останува непроменет.

Пораките се руттираат според именскиот простор на `kind`, а `req_id` ги поврзува барањата и одговорите; теретот може да носи секој [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) тип.

## Користење и интерфејс

```rust
//! Демонстрација за размена на ControlMsg преку два мемориски контролни канали, со кодирање/декодирање на краеви и терет.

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

// Неполн waker: футури на меморискиот канал секогаш се веднаш подготвени
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable со празна имплементација нема да го де-реферира data покажувачот
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Меморискиот канал не се суспендира"),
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

  // Секој mpath-codec тип може да се кодира како терет на контролна порака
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

`ControlMsg { kind, req_id, payload }` е единствениот омоток на мрежата. Се кодира како `[u16 kind | u32 req_id | varint должина | payload]`, максимална должина на терет `MAX_MSG_PAYLOAD` (64 KiB), над границата се враќа грешка.

`new(kind, req_id, payload)` конструира порака; `in_namespace(&RangeInclusive<u16>)` проверува дали `kind` припаѓа на дадениот именски простор.

### Именски простори

| Константа       | Интервал        | Намена                                                                       |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Сеансно рукоцепање и преговори за мулти-пат метаподатоци                     |
| `NS_PUNCH`      | 0x0100..=0x01FF | Размена на конфигурација за пробување и координација на истовремено отворање |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Мулти-портово пробување на конусен NAT                                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Степенска прогноза и скенирање на портови за симетричен NAT                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Истовремено отворање преку TCP                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Апликациски сопствени екстензии                                              |

### `PeerEndpoint` и `EndpointKind`

`EndpointKind` е `Direct`, `Relay`, `Ssh` или `Custom(u8)`, што означува подна мрежна основа за старт на контролен канал. `PeerEndpoint { kind, addr }` чува непроѕирни адресни бајтови; `new(kind, addr)`, `direct`, `relay`, `ssh` се користат за конструкција; максимална должина на адреса `MAX_ENDPOINT_LEN` (1024 бајта).

### `ControlChannel`

Успоставениот контролен канал мора само да имплементира четири асинхронски методи:

- `remote_endpoint()`: адреса на противната страна.
- `send(&ControlMsg)`: испраќа една порака.
- `recv()`: прима следнава порака, враќа `Closed` кога каналот е затворен.
- `close()`: го затвора каналот.

Вратениот future нема `Send` ограничување, моделот по-јадро-нишки може директно да се користи.

### Кодирање/декодирање на терет

- `encode_payload_vec(value)`: кодира директно на heap, заштедувајќи привремен буфер.
- `decode_payload::<T>(payload)`: декодира целосен терет, одбива заостанати бајтови.

### Грешки

`Error` покрива грешки на кодирање/декодирање `Codec`, I/O грешки `Io`, сопствени грешки `Custom`, затворен канал `Closed`, должина над граница `TooLarge`, неочекуван тип на порака `UnexpectedKind { expected, got }` и `Timeout`.
