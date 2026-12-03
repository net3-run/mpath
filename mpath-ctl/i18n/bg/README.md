# Развързани съобщения на контролната равнина

Дефинира абстракции за канал за стартиране и сигнализиране на контролната равнина. Горният слой само изпраща и получава пликове `ControlMsg` и адреси `PeerEndpoint` и не е необходимо да познава NAT, пробиване или типове на равнината на данни; при подмяна на долния слой със SSH, ретранслатор или персонализиран транспорт кодът на протоколния слой не се променя.

Съобщенията се маршрутизират според пространството от имена, към което принадлежи `kind`, а `req_id` свързва заявките с отговорите; полезният товар може да носи произволен тип от [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Употреба и интерфейс

```rust
//! Демонстрира два контролни канала в паметта, които обменят ControlMsg, и кодира и декодира крайна точка и полезен товар.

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

// Waker без операция: future на канала в паметта винаги е незабавно готов
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable с празна реализация няма да дереферира указателя data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Каналът в паметта не може да блокира"),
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

  // Всеки тип от mpath-codec може да бъде кодиран като полезен товар на контролно съобщение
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

`ControlMsg { kind, req_id, payload }` е единственият мрежов плик. Кодира се като `[u16 kind | u32 req_id | varint дължина | payload]`; горната граница на полезния товар е `MAX_MSG_PAYLOAD` (64 KiB), а при превишаване се връща грешка.

`new(kind, req_id, payload)` създава съобщение; `in_namespace(&RangeInclusive<u16>)` проверява дали `kind` попада в указаното пространство от имена.

### Пространства от имена

| Константа       | Интервал        | Предназначение                                                            |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Ръкостискане на сесия и договаряне на метаданни за многопътност           |
| `NS_PUNCH`      | 0x0100..=0x01FF | Обмен на конфигурация за пробиване и координация на едновременно отваряне |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Многопортово пробиване при конусен NAT                                    |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Прогнозиране на стъпки и сканиране на портове при симетричен NAT          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Едновременно отваряне на TCP                                              |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Персонализирани разширения на приложението                                |

### `PeerEndpoint` и `EndpointKind`

`EndpointKind` е `Direct`, `Relay`, `Ssh` или `Custom(u8)` и представя подлежащата мрежа, която стартира контролния канал. `PeerEndpoint { kind, addr }` съхранява непрозрачни байтове на адрес; `new(kind, addr)`, `direct`, `relay`, `ssh` се използват за конструиране; горната граница на адреса е `MAX_ENDPOINT_LEN` (1024 байта).

### `ControlChannel`

Установеният контролен канал трябва да реализира само четири асинхронни метода:

- `remote_endpoint()`: адрес на отсрещната страна.
- `send(&ControlMsg)`: изпраща едно съобщение.
- `recv()`: получава следващото съобщение; при затворен канал връща `Closed`.
- `close()`: затваря канала.

Върнатият future няма ограничение `Send`; моделът с по една нишка на ядро може да го използва директно.

### Кодиране и декодиране на полезния товар

- `encode_payload_vec(value)`: кодира директно в heap, спестявайки временен буфер.
- `decode_payload::<T>(payload)`: декодира целия полезен товар, отхвърляйки остатъчни байтове.

### Грешки

`Error` покрива грешки при кодиране/декодиране `Codec`, I/O грешки `Io`, персонализирани грешки `Custom`, затворен канал `Closed`, превишена дължина `TooLarge`, несъответствие на типа на съобщението `UnexpectedKind { expected, got }` и таймаут `Timeout`.
