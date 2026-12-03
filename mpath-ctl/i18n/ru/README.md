# Декопированные сообщения контрольной плоскости

Определяет абстракцию инициализации контрольной плоскости и сигнального канала. Верхний уровень лишь обменивается конвертами `ControlMsg` и адресами `PeerEndpoint`, не needing to знать о NAT, пробитии или типе пользовательской плоскости; при замене нижнего уровня на SSH, ретрансляцию или собственный транспорт код протокольного слоя остаётся неизменным.

Сообщения маршрутизируются по пространству имён, к которому принадлежит `kind`; запросы и ответы связываются через `req_id`. Полезная нагрузка может содержать произвольный тип [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Использование и интерфейс

```rust
//! Демонстрация обмена ControlMsg между двумя контрольными каналами в памяти, а также кодирования и декодирования конечных точек и полезной нагрузки.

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

// Waker бездействия: future контрольного канала в памяти всегда готов немедленно
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: пустая реализация vtable не разыменовывает указатель data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Канал в памяти не блокируется"),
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

  // Любой тип mpath-codec может быть закодирован как полезная нагрузка контрольного сообщения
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

`ControlMsg { kind, req_id, payload }` — единственный сетевой конверт. Кодирование: `[u16 kind | u32 req_id | varint длина | payload]`, максимальный размер полезной нагрузки `MAX_MSG_PAYLOAD` (64 КиБ), превышение возвращает ошибку.

`new(kind, req_id, payload)` создаёт сообщение; `in_namespace(&RangeInclusive<u16>)` проверяет, принадлежит ли `kind` указанному пространству имён.

### Пространства имён

| Константа       | Диапазон        | Назначение                                                         |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Рукопожатие сессии и согласование метаданных многопутности         |
| `NS_PUNCH`      | 0x0100..=0x01FF | Обмен конфигурацией пробития и координация одновременного открытия |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Многопортовое пробитие конусообразного NAT                         |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Предсказание шага симметричного NAT и сканирование портов          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Одновременное открытие TCP                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Пользовательские расширения приложения                             |

### `PeerEndpoint` и `EndpointKind`

`EndpointKind` принимает значения `Direct`, `Relay`, `Ssh` или `Custom(u8)` и обозначает нижележащую сеть для запуска контрольного канала. `PeerEndpoint { kind, addr }` хранит непрозрачные байты адреса; `new(kind, addr)`, `direct`, `relay`, `ssh` используются для конструирования; максимальная длина адреса `MAX_ENDPOINT_LEN` (1024 байта).

### `ControlChannel`

Установленный контрольный канал требует реализации четырёх асинхронных методов:

- `remote_endpoint()`: адрес контрагента.
- `send(&ControlMsg)`: отправка одного сообщения.
- `recv()`: приём следующего сообщения, при закрытии канала возвращает `Closed`.
- `close()`: закрытие канала.

Возвращаемые future не имеют ограничения `Send`, модель «поток на ядро» может использоваться напрямую.

### Кодирование и декодирование полезной нагрузки

- `encode_payload_vec(value)`: кодирование непосредственно в куче, без промежуточного буфера.
- `decode_payload::<T>(payload)`: декодирование полной полезной нагрузки, отклонение завершающих байтов.

### Ошибки

`Error` покрывает ошибки кодирования/декодирования `Codec`, I/O-ошибки `Io`, пользовательские ошибки `Custom`, закрытие канала `Closed`, превышение длины `TooLarge`, несовпадение типа сообщения `UnexpectedKind { expected, got }` и тайм-аут `Timeout`.
