# Алыскыланган башкаруу жазытынын билдирүүлөрү

Башкаруу жазытынын иштетүү жана сигнализация каналы абстракциясын аныктайт. Жогорку деңгээл `ControlMsg` конвертилерин жана `PeerEndpoint` адреслерин гана жөнөтүп, кабыл алат; NAT, тескерүү же маалымат жазытынын түрлөрүн билүү зарыл эмес. Төмөнкү деңгээлди SSH, ретрансляция же өзгөчө жеткирүүгө алмаштырганда, протокол деңгээлиндеги код өзгөрбөйт.

Билдирүүлөр `kind` кирген аты-үйлөм боюнча маршрутталады, `req_id` менен суроо жана жооп байланыштырылат; жүк каалаган [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) типин ташый алат.

## Колдонуу жана интерфейс

```rust
//! Эки жадкалык башкаруу каналында ControlMsg алмашуусун жана чекиттер менен жүктүрдү коддоону/декоддоону көрсөтөт.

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

// Иш кылбас waker: жадкалык каналдын future дайыма дароо даяр
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Бош иштетүүдөгү vtable data көрсөткүчүн чечебейт
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Жадкалык канал такылабайт"),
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

  // Каалаган mpath-codec типин башкаруу билдирүүсүнүн жүгү катары коддоого болоот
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

`ControlMsg { kind, req_id, payload }` — бир жалагыз тармак бою конверт. Коддоо `[u16 kind | u32 req_id | varint узундугу | payload]` түрүндө; жүк чектөөсү `MAX_MSG_PAYLOAD`（64 KiB），чектен ашып кетсе ката кайтарат.

`new(kind, req_id, payload)` билдирүү курастырат; `in_namespace(&RangeInclusive<u16>)` `kind` белгиленген аты-үйлөмдө экенин текшерет.

### Аты-үйлөмдөр

| Туруктуу        | Аралык          | Колдонуу                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Сессия кол алышуу жана көп жолдуу метамаалыматтарды макулдашуу  |
| `NS_PUNCH`      | 0x0100..=0x01FF | Тескерүү жөндөлмөсүн алмашуу жана бир учурда ачуу координациясы |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Конустук NAT көп порттуу тескерүү                               |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Симметриялуу NAT кадам болжолдоо жана порт сканерлөө            |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP бир учурда ачуу                                             |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Колдонмону өзгөчө кеңейтүүлөрү                                  |

### `PeerEndpoint` жана `EndpointKind`

`EndpointKind` — `Direct`, `Relay`, `Ssh` же `Custom(u8)` болуп, башкаруу каналын иштетүүчү төмөнкү тармакты көрсөтөт. `PeerEndpoint { kind, addr }` айкын эмес адрес бүтүндөрүн сактайт; `new(kind, addr)`, `direct`, `relay`, `ssh` куруу үчүн колдонулат; адрес чектөөсү `MAX_ENDPOINT_LEN`（1024 байт）.

### `ControlChannel`

Куралган башкаруу каналы төрт асинхрондуу ыкманы гана иштетүүсү керек:

- `remote_endpoint()`: каршы тараптын адреси.
- `send(&ControlMsg)`: бир билдирүү жөнөтүү.
- `recv()`: кийинки билдирүүнү кабыл алуу; канал жабылса `Closed` кайтарат.
- `close()`: каналды жабуу.

Кайтарылган future `Send` чектөөсүн камтыбайт, ар бир нукка бир поток моделине түз колдонулат.

### Жүктү коддоо/декоддоо

- `encode_payload_vec(value)`: түздөн-түз жыгачта коддоо, убактылуу буферден арылат.
- `decode_payload::<T>(payload)`: толук жүктү декоддоо, артында калган байттарды четке яктайт.

### Ката

`Error` коддоо/декоддоо катасы `Codec`, I/O катасы `Io`, өзгөчө ката `Custom`, канал жабылуу `Closed`, узундук чеги ашкан `TooLarge`, билдирүү түрү дал келбеген `UnexpectedKind { expected, got }` жана убакыт аяктоо `Timeout` камтылат.
