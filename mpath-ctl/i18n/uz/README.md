# Boshqaruv qatlami xabarlarini ajratish

Boshqaruv qatlami yoqilishi va signal kanali abstraksiyasini belgilaydi. Yuqori qatlam faqat `ControlMsg` konvertlari va `PeerEndpoint` manzillarni yuboradi hamda qabul qiladi; NAT, teshik ochish yoki ma'lumot qatlami turlarini bilish shart emas. Pastki qatlamni SSH, relay yoki maxsus uzatishga almashtirganda, protokol qatlami kodi o'zgarmaydi.

Xabarlar `kind` ga tegishli nomlashuv bo'yicha yo'naltiriladi, so'rovlarni javoblar bilan bog'lash uchun `req_id` ishlatiladi; yuklama istalgan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) turini o'z ichiga olishi mumkin.

## Ishlatish va interfeys

```rust
//! Ikkita xotira ichidagi boshqaruv kanali orqali ControlMsg almashinuvi hamda nuqta va yuklama kodlash/dekodlashini ko'rsatadi.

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

// No-op waker: xotira kanali futurelari doim darhol tayyor
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: bo'sh implementatsiyaning vtable'i data ko'rsatkichini yechmaydi
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Xotira kanali kutuvga o'tmaydi"),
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

  // Istalgan mpath-codec turi boshqaruv xabari yuklamasi sifatida kodlanishi mumkin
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

`ControlMsg { kind, req_id, payload }` — yagona online konvert. Kodlash: `[u16 kind | u32 req_id | varint uzunlik | payload]`, yuklama yuqori chegarasi `MAX_MSG_PAYLOAD` (64 KiB), chekdan oshganda xatolik qaytariladi.

`new(kind, req_id, payload)` xabar yaratadi; `in_namespace(&RangeInclusive<u16>)` `kind` berilgan nomlashuvga to'g'ri kelishini tekshiradi.

### Nomlashuvlar

| Doimiy          | Oraliq          | Maqsad                                                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sessiya qo'li va ko'p yo'nalishli meta ma'lumot kelishuvi                 |
| `NS_PUNCH`      | 0x0100..=0x01FF | Teshik ochish sozlamalari almashinuvi va bir vaqtda ochish moslashtirishi |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konus NAT ko'p portli teshik ochish                                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simmetrik NAT qadamli prognoz va port skanerlashi                         |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP bir vaqtda ochish                                                     |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Ilova uchun maxsus kengaytmalar                                           |

### `PeerEndpoint` va `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` yoki `Custom(u8)` bo'lib, boshqaruv kanalini yoqadigan pastki tarmoqni ifodalaydi. `PeerEndpoint { kind, addr }` shaffif manzil baytlarini saqlaydi; `new(kind, addr)`, `direct`, `relay`, `ssh` yaratish uchun ishlatiladi. Manzil yuqori chegarasi `MAX_ENDPOINT_LEN` (1024 bayt).

### `ControlChannel`

O'rnatilgan boshqaruv kanali faqat to'rtta asinxron metodni amalga oshirishi kifoya:

- `remote_endpoint()`: muqobil nuqta manzili.
- `send(&ControlMsg)`: bitta xabar yuborish.
- `recv()`: keyingi xabarni qabul qilish, kanal yopilganda `Closed` qaytaradi.
- `close()`: kanalni yopish.

Qaytariladigan future'larda `Send` cheklovi yo'q, har yadro uchun thread modeli to'g'ridan-to'g'ri qo'llaniladi.

### Yuklama kodlash/dekodlash

- `encode_payload_vec(value)`: to'g'ridan-to'g'ri heap'da kodlash, vaqtinchalik buferdan qutillar.
- `decode_payload::<T>(payload)`: to'liq yuklamani dekodlash, ortiqcha baytlarni rad etadi.

### Xatoliklar

`Error` kodlash/dekodlash xatoliklari `Codec`, I/O xatoliklari `Io`, maxsus xatoliklar `Custom`, kanal yopilishi `Closed`, uzunlik chekdan oshishi `TooLarge`, xabar turi mos kelmasligi `UnexpectedKind { expected, got }` va vaqt tugashi `Timeout` ni qamrab oladi.
