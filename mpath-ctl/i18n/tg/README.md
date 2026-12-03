# Паёмҳои сатҳи идоракунии ҷудокардашуда

Абстраксияи оғози сатҳи идоракунӣ ва каналҳои сигналинг. Қабати болоӣ танҳо куфтори `ControlMsg` ва суроғаи `PeerEndpoint`-ро мерӯяд ва мефиристад, бидуни донистани NAT, сӯрохкунӣ ё намуди сатҳи маълумот; вақте қабати поёнӣ ба SSH, реле ё интиқоли мусоид иваз шавад, коди қабати протокол тағйир намеёбад.

Паёмҳо тибқи фазои номи `kind` роутинг мешаванд, бо `req_id` дархост ва ҷавоб ба ҳам алоқаманд мешаванд; бор метавонад ҳар намуди [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ро бардорад.

## Истифода ва интерфейси

```rust
//! Намоиши ивазкунии ControlMsg байни ду канали идоракунии ҳофиза, инчунин коди декод кардани endpoint ва бор.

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

// waker-и беамал: future-и канали ҳофиза ҳамеша фавран тай аст
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable-и амалишикунӣи хол pointer-и data-ро намекушояд
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("канали ҳофиза таваққуф намешавад"),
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

  // ҳар намуди mpath-codec метавонад ба Бори паёми идоракунӣ код шавад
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

`ControlMsg { kind, req_id, payload }` ягона куфтори интиқол аст. Кодшавӣ: `[u16 kind | u32 req_id | varint дарозӣ | payload]`, маҳдудии бор `MAX_MSG_PAYLOAD` (64 KiB), зиёдтар хато бармеояд.

`new(kind, req_id, payload)` паёмро месозад; `in_namespace(&RangeInclusive<u16>)` муайян мекунад, ки `kind` дар фазои номи муайяншуда ҷойгир аст ё не.

### Фазои номҳо

| Доимӣ           | Интервал        | Мақсад                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Дастидодани сеҳсӣ ва музокираи метамаълумоти бисёррав         |
| `NS_PUNCH`      | 0x0100..=0x01FF | Ивазкунии танзими сӯрохкунӣ ва мувошиқсозии кушодани ҳамзамон |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Сӯрохкунии бисёрпортии NAT-и конӣ                             |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Пешгӯии қадамбалақа ва скани портҳои NAT-и симметрӣ           |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Кушодани ҳамзамони TCP                                        |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Васеъкунии мусоидаи барнома                                   |

### `PeerEndpoint` ва `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` ё `Custom(u8)` аст, ки қабати шабакаи зерини канали идоракунӣ-ро ифода мекунад. `PeerEndpoint { kind, addr }` байтҳои суроғаи шаффофро нигоҳ медорад, `new(kind, addr)`, `direct`, `relay`, `ssh` барои сохтан истифода мешаванд; дарозии суроға `MAX_ENDPOINT_LEN` (1024 байт).

### `ControlChannel`

Канали идоракунии барқароршуда танҳо бояд чор усули асинхронӣ-ро амалӣ кунад:

- `remote_endpoint()`: суроғаи муқобил.
- `send(&ControlMsg)`: як паём фирифтан.
- `recv()`: паёми ояндаро гирифтан, вақте канал пӯшида шавад `Closed` бармеояд.
- `close()`: каналиро пӯшидан.

future-и бардошташуда маҳдудияти `Send` надорад, модели хар-ядро метавонад мустақиман истифода шавад.

### Коди декод кардани бор

- `encode_payload_vec(value)`: мустақиман дар ҳофизаи пайваста код мекунад, бе бӯфери муваққатӣ.
- `decode_payload::<T>(payload)`: боми борро декод мекунад, байтҳои боқимондаро рад мекунад.

### Хатоҳо

`Error` хатоҳои коди декод `Codec`, хатоҳои I/O `Io`, хатоҳои мусоид `Custom`, пӯшидани канал `Closed`, аз маҳдудияти дарозӣ гузаштан `TooLarge`, мувофиқ набудани намуди паём `UnexpectedKind { expected, got }` ва таъхир `Timeout`-ро фаро мегирад.
