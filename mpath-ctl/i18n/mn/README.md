# Хяналтын хавтгайн салгагдсан мессежүүд

Хяналтын хавтгай эхлүүлэх ба шугамын замын абстракцийг тодорхойлсон. Дээд давхарга нь зөвхөн `ControlMsg` хууч болон `PeerEndpoint` хаягийг илгээж авдаг, NAT, хундлага эсвэл өгөгдлийн хавтгайн төрлийг мэдэх шаардлагагүй; доод давхаргыг SSH, шугамчлал эсвэл бие даагч дамжуулалтаар солих үед протоколын давхаргын код өөрчлөгдөхгүй.

Мессежүүдийг `kind` байрлах нэр орноор чиглүүлдэг, `req_id`-ээр хүсэлт ба хариуг холбодог; ачаалалд [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ямар ч төрлийг ачаалах боломжтой.

## Хэрэглээ болон интерфэйс

```rust
//! Хоёр санах ойн хяналтын зам ControlMsg солилцох болон төгсгөл, ачаалал кодлох-задрал үзүүлэх.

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

// Ямар ч үйлдэл хийхгүй waker: санах ойн замын future үргэлж шууд бэлэн байдаг
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Боосон хэрэгжүүлэлтийн vtable data тэмдэглэгээг задлахгүй
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Санах ойн зам түр зогсохгүй"),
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

  // Ямар ч mpath-codec төрлийг хяналтын мессежийн ачаалал болгон кодлох боломжтой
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

`ControlMsg { kind, req_id, payload }` нь цорын ганц сүлжээ дээрх хууч юм. Кодлох хэлбэр `[u16 kind | u32 req_id | varint урт | payload]`, ачааллын дээд хязгаар `MAX_MSG_PAYLOAD` (64 KiB), хязгаар хэтэрвэл алдаа буцаана.

`new(kind, req_id, payload)` нь мессеж үүсгэнэ; `in_namespace(&RangeInclusive<u16>)` нь `kind` нь тодорхойлсон нэр орны дотор байгаа эсвэл үүгийг шалгана.

### Нэр орон

| Тогтмол         | Завсар          | Зориулалт                                                      |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Сессийн гар амлалт болон олон замын мета өгөгдөл зөвшилцөх     |
| `NS_PUNCH`      | 0x0100..=0x01FF | Хундлагын тохиргоо солилцох болон нэгэн зэрэг нээх зохицуулалт |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Конус NAT олон порт хундлага                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Симметрик NAT алхам таамаглал болон порт скан                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP нэгэн зэрэг нээх                                           |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Аппликешний бие даагч өргөтгөл                                 |

### `PeerEndpoint` ба `EndpointKind`

`EndpointKind` нь `Direct`, `Relay`, `Ssh` эсвэл `Custom(u8)` бөгөөд хяналтын замыг эхлүүлэх доод сүлжээг илэрхийлнэ. `PeerEndpoint { kind, addr }` нь тод биш хаягийн байтуудыг хадгална, `new(kind, addr)`, `direct`, `relay`, `ssh` нь үүсгэхэд хэрэглэнэ; хаягийн дээд хязгаар `MAX_ENDPOINT_LEN` (1024 байт).

### `ControlChannel`

Төвлөсөн хяналтын зам зөвхөн дөрвөн асинхрон аргыг хэрэгжүүлэх:

- `remote_endpoint()`: Эсрэг талын хаяг.
- `send(&ControlMsg)`: Нэг мессеж илгээх.
- `recv()`: Дараагийн мессежийг авах, зам хаагдвал `Closed` буцаана.
- `close()`: Зам хаах.

Буцааж буй future нь `Send` хязгаарлалтгүй, цас тутамд утас загвар шууд хэрэглэж болно.

### Ачаалал кодлох-задрал

- `encode_payload_vec(value)`: Шууд куч дээр кодлох, түр дунд хадгалалтыг хасна.
- `decode_payload::<T>(payload)`: Бүтэн ачаалалыг задлах, дараах байтуудыг татгалзана.

### Алдаа

`Error` нь кодлох-задралын алдаа `Codec`, I/O алдаа `Io`, бие даагч алдаа `Custom`, зам хаагдсан `Closed`, урт хязгаар хэтэрнэ `TooLarge`, мессежийн төрөл зөрүүтэй `UnexpectedKind { expected, got }` болон хугацаа дуусах `Timeout`-ийг хамарна.
