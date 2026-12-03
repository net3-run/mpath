# Ажыратылған басқару жазықтығы хабарламалары

Басқару жазықтығының іске қосылуы мен сигналдық арналар абстракциясын анықтайды. Жоғарғы қабат тек `ControlMsg` конвертін және `PeerEndpoint` мекенжайын қабылдап, жібереді, NAT, тесік жару немесе деректер жазықтығының түрін білуі қажет емес; астыңғы қабатты SSH, реле немесе теңшелетін тасымалдауға ауыстырғанда, протокол қабатының коды өзгермейді.

Хабарламалар `kind` кіретін атаулар кеңістігі бойынша маршрутталады, `req_id` арқылы сұраныс пен жауап байланыстырылады; пайдалы жүктеме кез келген [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) түрін тасымалдай алады.

## Пайдалану және интерфейстер

```rust
//! Екі жадтағы басқару арнасының ControlMsg алмасуын және эндпойнт пен пайдалы жүктемені кодтау/декодтауды көрсетеді.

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

// Әрекетсіз waker: жадтағы арнаның future-ы әрқашан бірден дайын болады
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: бос іске асырылған vtable data көрсеткішін dereference етпейді
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Жадтағы арна ілінбейді"),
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

  // Кез келген mpath-codec түрі басқару хабарламасының пайдалы жүктемесі ретінде кодтала алады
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

`ControlMsg { kind, req_id, payload }` — жалғыз желілік конверт. Кодтау пішімі `[u16 kind | u32 req_id | varint ұзындығы | payload]`, пайдалы жүктеме шегі `MAX_MSG_PAYLOAD` (64 KiB), шектен асып кетсе қате қайтарады.

`new(kind, req_id, payload)` хабарлама құрастырады; `in_namespace(&RangeInclusive<u16>)` `kind` көрсетілген атаулар кеңістігіне кіретінін анықтайды.

### Атаулар кеңістігі

| Тұрақты         | Аралық          | Мақсаты                                                             |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Сеанс қол алысуы және көпжолды метадеректерді келісу                |
| `NS_PUNCH`      | 0x0100..=0x01FF | Тесік жару конфигурациясын алмасу және бір мезгілде ашуды үйлестіру |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Конустық NAT арқылы көп портты тесік жару                           |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Симметриялық NAT үшін қадамды болжау және портты сканерлеу          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP бір мезгілде ашу                                                |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Қолданбаның теңшелетін кеңейтімдері                                 |

### `PeerEndpoint` және `EndpointKind`

`EndpointKind` — `Direct`, `Relay`, `Ssh` немесе `Custom(u8)`, басқару арнасын іске қосатын астыңғы желіні білдіреді. `PeerEndpoint { kind, addr }` мөлдір емес мекенжай байттарын сақтайды, `new(kind, addr)`, `direct`, `relay`, `ssh` құрастыру үшін қолданылады; мекенжай шегі `MAX_ENDPOINT_LEN` (1024 байт).

### `ControlChannel`

Құрылған басқару арнасы тек төрт асинхронды әдісті іске асыруы керек:

- `remote_endpoint()`: қарсы тараптың мекенжайы.
- `send(&ControlMsg)`: бір хабарлама жіберу.
- `recv()`: келесі хабарламаны қабылдау; арна жабылғанда `Closed` қайтарады.
- `close()`: арнаны жабу.

Қайтарылатын future-ға `Send` шектеуі қойылмайды; әр ядроға бір ағын моделі оны тікелей пайдалана алады.

### Пайдалы жүктемені кодтау және декодтау

- `encode_payload_vec(value)`: үймеде тікелей кодтайды, уақытша буферді қажет етпейді.
- `decode_payload::<T>(payload)`: толық пайдалы жүктемені декодтайды, соңындағы артық байттарды қабылдамайды.

### Қателер

`Error` кодтау/декодтау қатесі `Codec`, I/O қатесі `Io`, теңшелетін қате `Custom`, арнаның жабылуы `Closed`, ұзындықтың шектен асуы `TooLarge`, хабарлама түрінің сәйкес келмеуі `UnexpectedKind { expected, got }` және тайм-аут `Timeout` қамтиды.
