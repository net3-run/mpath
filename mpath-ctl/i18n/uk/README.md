# Розв'язані повідомлення площини керування

Визначає абстракцію каналів запуску та сигналізації площини керування. Верхні рівні лише надсилають і отримують конверти `ControlMsg` та адреси `PeerEndpoint`, їм не потрібно знати про NAT, пробивання отворів чи тип площини даних; коли базовий рівень замінюється на SSH, ретрансляцію або власний транспорт, код протокольного рівня не змінюється.

Повідомлення маршрутизуються за простором імен, до якого належить `kind`, а `req_id` використовується для зв'язування запитів і відповідей; корисне навантаження може містити будь-який тип [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Використання та інтерфейс

```rust
//! Демонструє обмін ControlMsg між двома каналами керування в пам'яті та кодування й декодування кінцевих точок і корисного навантаження.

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

// Waker без операцій: future каналу в пам'яті завжди негайно готовий
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable з порожньою реалізацією не розіменовує покажчик data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("канал у пам'яті не призупиняється"),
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

  // Будь-який тип mpath-codec можна закодувати як корисне навантаження повідомлення керування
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

`ControlMsg { kind, req_id, payload }` — єдиний мережевий конверт. Кодується як `[u16 kind | u32 req_id | varint довжина | payload]`, максимальний розмір корисного навантаження `MAX_MSG_PAYLOAD` (64 KiB); у разі перевищення повертається помилка.

`new(kind, req_id, payload)` створює повідомлення; `in_namespace(&RangeInclusive<u16>)` перевіряє, чи `kind` належить до вказаного простору імен.

### Простори імен

| Константа       | Діапазон        | Призначення                                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Рукостискання сесії та узгодження метаданих багатошляховості               |
| `NS_PUNCH`      | 0x0100..=0x01FF | Обмін конфігурацією пробивання отворів і координація одночасного відкриття |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Багатопортове пробивання отворів для конусного NAT                         |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Покрокове передбачення та сканування портів для симетричного NAT           |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Одночасне відкриття TCP                                                    |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Власні розширення застосунків                                              |

### `PeerEndpoint` і `EndpointKind`

`EndpointKind` — це `Direct`, `Relay`, `Ssh` або `Custom(u8)`, що позначає базову мережу для запуску каналу керування. `PeerEndpoint { kind, addr }` зберігає непрозорі байти адреси; `new(kind, addr)`, `direct`, `relay`, `ssh` використовуються для створення; максимальна довжина адреси `MAX_ENDPOINT_LEN` (1024 байти).

### `ControlChannel`

Усталений канал керування має лише реалізувати чотири асинхронні методи:

- `remote_endpoint()`: адреса віддаленої сторони.
- `send(&ControlMsg)`: надсилає одне повідомлення.
- `recv()`: отримує наступне повідомлення; коли канал закрито, повертає `Closed`.
- `close()`: закриває канал.

Повернутий future не має обмеження `Send`, тому модель «потік на ядро» може використовувати його безпосередньо.

### Кодування та декодування корисного навантаження

- `encode_payload_vec(value)`: кодує безпосередньо в купі, обходячись без тимчасового буфера.
- `decode_payload::<T>(payload)`: декодує повне корисне навантаження, відхиляючи хвостові байти.

### Помилки

`Error` охоплює помилки кодування/декодування `Codec`, помилки вводу/виводу `Io`, власні помилки `Custom`, закриття каналу `Closed`, перевищення довжини `TooLarge`, невідповідність типу повідомлення `UnexpectedKind { expected, got }` і тайм-аут `Timeout`.
