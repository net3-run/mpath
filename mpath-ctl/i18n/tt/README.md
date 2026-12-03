# Аерылган контроль планы хәбәрләре

Контроль план ышанынуы һәм сигнализация каналы абстракциясен билгели. Югары катлау бары тик `ControlMsg` конвертларын һәм `PeerEndpoint` адресларын җибәрә-ала, NAT, пунч яки даныш план типларын белергә кирәкми; түбән катлауны SSH, ретрансляция яки үз тапшыруына алмаштырганда, протокол катындагы код үзгәрми.

Хәбәрләр `kind` исеменнән аерылган пространство буенча юллана, `req_id` белән сорау һәм җавап бәйләнә; йөккә теләсә кайсы [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) типы кушыла ала.

## Куллану һәм интерфейслар

```rust
//! Ике эчтәге контроль каналы аша ControlMsg алмаштыруны, адрес һәм йөк кодлау-декодлавын күрсәтә.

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

// Эшсыз waker: эчтәге каналның future-лары һәрвакыт дәрәл әзер
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: буш vtable data күрсәткечен тикшерми
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Эчтәге канал өзмәс"),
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

  // Теләсә кайсы mpath-codec типы контроль хәбәре йөге буларак кодлана ала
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

`ControlMsg { kind, req_id, payload }` — бердәнбер линия конверты. Кодлау: `[u16 kind | u32 req_id | varint озынлык | payload]`, йөк өсте чиге `MAX_MSG_PAYLOAD` (64 KiB), чиктан артык хата кайтара.

`new(kind, req_id, payload)` хәбәр төзи; `in_namespace(&RangeInclusive<u16>)` `kind` билгеләнгән исемлектә бар-юын тикшерә.

### Исемлекләр

| Константа       | Аралык          | Кулланылуы                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Сессия тәртибе һәм күп юллы метаданалар килешүе                     |
| `NS_PUNCH`      | 0x0100..=0x01FF | Пунч конфигурациясе алмаштыруы һәм бер үк вакытта ачу координациясе |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Конуслы NAT күп портлы пунчлау                                      |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Симметрик NAT адым бәяләү һәм порт тикшерүе                         |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP бер үк вакытта ачу                                              |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Кулланучы үз киңәйтүе                                               |

### `PeerEndpoint` һәм `EndpointKind`

`EndpointKind` — `Direct`, `Relay`, `Ssh` яки `Custom(u8)`, контроль каналын ышаныну өчен түбән катлам челтәрен күрсәтә. `PeerEndpoint { kind, addr }` ачык булмаган адрес байтларын саклый; `new(kind, addr)`, `direct`, `relay`, `ssh` төзү өчен кулланыла; адрес өсте чиге `MAX_ENDPOINT_LEN` (1024 байт).

### `ControlChannel`

Барлыктагы контроль каналы дүрт асинхрон ышанынуы гына гамәлгә ашырырга тиеш:

- `remote_endpoint()`: каршы як адресы.
- `send(&ControlMsg)`: бер хәбәр җибәрү.
- `recv()`: киләсе хәбәрне алу, канал ябылганда `Closed` кайтара.
- `close()`: каналны ябу.

Кайтарылучан future-ларда `Send` чикләүе юк, чеккә бер поток моделе турыдан-туры кулланыла.

### Йөк кодлау-декодлау

- `encode_payload_vec(value)`: турыдан-туры җыелмада кодлау, вакытлы буфер кирәкми.
- `decode_payload::<T>(payload)`: тулы йөкне декодлау, артындагы байтларны баш тарта.

### Хаталар

`Error` кодлау-декодлау хатасы `Codec`, I/O хатасы `Io`, үз хата `Custom`, канал ябылган `Closed`, озынлык чиген арттыру `TooLarge`, хәбәр тыбы туры килмәү `UnexpectedKind { expected, got }` һәм вакыт чикләнүе `Timeout` ышанынуларын каплый.
