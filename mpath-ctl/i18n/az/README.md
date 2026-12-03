# Ayrılmış idarəetmə müstəvisi mesajları

İdarəetmə müstəvisinin başlatma və siqnal kanalları abstraksiyasını təyin edir. Yuxarı qat yalnız `ControlMsg` zərfini və `PeerEndpoint` ünvanını göndərib qəbul edir, NAT, deşik açma və ya data müstəvisi növlərini bilməsinə ehtiyac yoxdur; aşağı qatı SSH, relay və ya fərdi ötürmə ilə əvəz etdikdə protokol qatının kodu dəyişmir.

Mesajlar `kind`-ın aid olduğu ad məkanına görə marşrutlaşdırılır, `req_id` ilə sorğu və cavab əlaqələndirilir; faydalı yük istənilən [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) növünü daşıya bilər.

## İstifadə və interfeys

```rust
//! İki yaddaş idarəetmə kanalının ControlMsg mübadiləsini və endpointlərin/faydalı yükün kodlaşdırılıb-dekodlaşdırılmasını nümayiş etdirir.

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

// Əməliyyatsız waker: yaddaş kanalının future-ı həmişə dərhal hazırdır
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: boş tətbiqin vtable-ı data göstəricisini dereferens etməyəcək
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("yaddaş kanalı heç vaxt asılı qalmaz"),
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

  // İstənilən mpath-codec növü idarəetmə mesajı faydalı yükü kimi kodlaşdırıla bilər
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

`ControlMsg { kind, req_id, payload }` yeganə şəbəkə zərfidir. Kodlaşdırma `[u16 kind | u32 req_id | varint uzunluq | payload]` formasındadır, faydalı yükün yuxarı həddi `MAX_MSG_PAYLOAD` (64 KiB), hədd aşıldıqda xəta qaytarılır.

`new(kind, req_id, payload)` mesaj yaradır; `in_namespace(&RangeInclusive<u16>)` `kind`-ın göstərilən ad məkanına düşüb-düşmədiyini müəyyən edir.

### Ad məkanları

| Sabit           | Aralıq          | Təyinat                                                                         |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sessiya əl sıxma və çoxyollu metadata razılaşdırması                            |
| `NS_PUNCH`      | 0x0100..=0x01FF | Deşik açma konfiqurasiyası mübadiləsi və eyni vaxtda açılışın əlaqələndirilməsi |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konus formalı NAT çoxportlu deşik açma                                          |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simmetrik NAT addım proqnozu və port skanı                                      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP eyni vaxtda açılış                                                          |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Tətbiqə məxsus fərdi genişləndirmələr                                           |

### `PeerEndpoint` və `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` və ya `Custom(u8)` olur və idarəetmə kanalını başladan alt qat şəbəkəsini göstərir. `PeerEndpoint { kind, addr }` qeyri-şəffaf ünvan baytlarını saxlayır, `new(kind, addr)`, `direct`, `relay`, `ssh` yaratmaq üçün istifadə olunur; ünvanın yuxarı həddi `MAX_ENDPOINT_LEN` (1024 bayt).

### `ControlChannel`

Qurulmuş idarəetmə kanalı yalnız dörd asinxron metodu tətbiq etməlidir:

- `remote_endpoint()`: qarşı tərəfin ünvanı.
- `send(&ControlMsg)`: bir mesaj göndərir.
- `recv()`: növbəti mesajı qəbul edir, kanal bağlandıqda `Closed` qaytarır.
- `close()`: kanalı bağlayır.

Qaytarılan future `Send` məhdudiyyəti daşımır; thread-per-core modelində birbaşa istifadə oluna bilər.

### Faydalı yükün kodlaşdırılması və dekodlaşdırılması

- `encode_payload_vec(value)`: birbaşa heap üzərində kodlaşdırır, müvəqqəti buferdən istifadəni aradan qaldırır.
- `decode_payload::<T>(payload)`: tam faydalı yükü dekodlaşdırır, sonrakı baytları rədd edir.

### Xətalar

`Error` kodlaşdırma/dekodlaşdırma xətası `Codec`, I/O xətası `Io`, fərdi xəta `Custom`, kanalın bağlanması `Closed`, uzunluğun həddi aşması `TooLarge`, mesaj növünün uyğunsuzluğu `UnexpectedKind { expected, got }` və vaxt aşımı `Timeout` hallarını əhatə edir.
