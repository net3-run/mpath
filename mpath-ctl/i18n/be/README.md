# Развязаныя паведамленні плоскасці кіравання

Вызначае абстракцыі для ініцыялізацыі плоскасці кіравання і сігнальных каналаў. Вышэйшыя ўзроўні толькі адпраўляюць і прымаюць канверты `ControlMsg` і адрасы `PeerEndpoint`, ім не трэба ведаць пра NAT, прабіццё NAT або тып плоскасці даных; пры замене базавага ўзроўню на SSH, рэтранслятар або ўласны транспарт код пратакольнага ўзроўню застаецца нязменным.

Паведамленні маршрутызуюцца паводле прасторы імёнаў, да якой належыць `kind`; запыты і адказы звязваюцца праз `req_id`. Карысная нагрузка можа ўтрымліваць значэнне любога тыпу [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Выкарыстанне і інтэрфейсы

```rust
//! Дэманстрацыя абмену ControlMsg паміж двума каналамі кіравання ў памяці, а таксама кадавання і дэкадавання канчатковых кропак і карыснай нагрузкі.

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

// Пусты waker: future каналаў у памяці заўсёды адразу гатовы
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: пустая рэалізацыя vtable не разыменоўвае паказальнік data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Канал у памяці не прыпыняецца"),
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

  // Любы тып mpath-codec можна закадаваць як карысную нагрузку паведамлення кіравання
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

`ControlMsg { kind, req_id, payload }` — адзіны канверт, які перадаецца па сетцы. Кадуецца ў фармаце `[u16 kind | u32 req_id | varint даўжыня | payload]`, памер карыснай нагрузкі абмежаваны `MAX_MSG_PAYLOAD` (64 KiB), пры перавышэнні вяртаецца памылка.

`new(kind, req_id, payload)` стварае паведамленне; `in_namespace(&RangeInclusive<u16>)` правярае, ці трапляе `kind` у зададзеную прастору імёнаў.

### Прасторы імёнаў

| Канстанта       | Дыяпазон        | Прызначэнне                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Устанаўленне сеансу і ўзгадненне шматшляховых метаданых              |
| `NS_PUNCH`      | 0x0100..=0x01FF | Абмен канфігурацыяй прабіцця NAT і каардынацыя адначасовага адкрыцця |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Шматпортавае прабіццё конуснага NAT                                  |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Прагназаванне кроку порта і сканаванне портаў для сіметрычнага NAT   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Адначасовае адкрыццё TCP                                             |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Уласныя пашырэнні прыкладанняў                                       |

### `PeerEndpoint` і `EndpointKind`

`EndpointKind` можа мець значэнне `Direct`, `Relay`, `Ssh` або `Custom(u8)` і паказвае базавую сетку, якая выкарыстоўваецца для ініцыялізацыі канала кіравання. `PeerEndpoint { kind, addr }` захоўвае неінтэрпрэтаваныя байты адраса; для стварэння выкарыстоўваюцца `new(kind, addr)`, `direct`, `relay` і `ssh`; даўжыня адраса абмежавана `MAX_ENDPOINT_LEN` (1024 байты).

### `ControlChannel`

Для ўсталяванага канала кіравання дастаткова рэалізаваць чатыры асінхронныя метады:

- `remote_endpoint()`: адрас аддаленага ўдзельніка.
- `send(&ControlMsg)`: адпраўляе адно паведамленне.
- `recv()`: прымае наступнае паведамленне; пры зачыненні канала вяртае `Closed`.
- `close()`: зачыняе канал.

Вяртаемыя future не маюць абмежавання `Send`, таму іх можна непасрэдна выкарыстоўваць у мадэлі з адным патокам на ядро.

### Кадаванне і дэкадаванне карыснай нагрузкі

- `encode_payload_vec(value)`: кадуе непасрэдна ў кучы, што дазваляе абысціся без часовага буфера.
- `decode_payload::<T>(payload)`: дэкадуе ўсю карысную нагрузку і адхіляе лішнія байты ў канцы.

### Памылкі

`Error` ахоплівае памылкі кадавання і дэкадавання `Codec`, памылкі ўводу-вываду `Io`, уласныя памылкі `Custom`, зачыненне канала `Closed`, перавышэнне даўжыні `TooLarge`, няадпаведны тып паведамлення `UnexpectedKind { expected, got }` і тайм-аўт `Timeout`.
