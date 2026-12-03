# Ayrıştırılmış kontrol düzlemi mesajları

Kontrol düzlemi başlatma ve sinyalleşme kanalı soyutlamasını tanımlar. Üst katman yalnızca `ControlMsg` zarfını ve `PeerEndpoint` adresini alıp gönderir; NAT, delik açma veya veri düzlemi türlerini bilmesi gerekmez; alttaki katman SSH, röle veya özel bir taşıma ile değiştirildiğinde protokol katmanı kodu değişmez.

Mesajlar, `kind` değerinin ait olduğu ad alanına göre yönlendirilir; istek ve yanıtlar `req_id` ile ilişkilendirilir; yük, herhangi bir [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) türünü taşıyabilir.

## Kullanım ve arayüz

```rust
//! İki bellek içi kontrol kanalının ControlMsg alışverişini ve uç nokta ile yükün kodlanıp çözülmesini gösterir.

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

// İşlem yapmayan waker: bellek içi kanalın future'ı her zaman hemen hazırdır
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Boş uygulamanın vtable'ı data işaretçisini dereference etmez
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("bellek içi kanal askıya alınmaz"),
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

  // Herhangi bir mpath-codec türü kontrol mesajı yükü olarak kodlanabilir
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

`ControlMsg { kind, req_id, payload }` hat üzerindeki tek zarftır. Kodlaması `[u16 kind | u32 req_id | varint uzunluk | payload]` şeklindedir; yük üst sınırı `MAX_MSG_PAYLOAD` (64 KiB) olup sınır aşılırsa hata döndürür.

`new(kind, req_id, payload)` mesaj oluşturur; `in_namespace(&RangeInclusive<u16>)` ise `kind` değerinin belirtilen ad alanına düşüp düşmediğini belirler.

### Ad alanı

| Sabit           | Aralık          | Amaç                                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Oturum el sıkışması ve çoklu yol meta verisi anlaşması             |
| `NS_PUNCH`      | 0x0100..=0x01FF | Delik açma yapılandırma alışverişi ve eşzamanlı açma koordinasyonu |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konik NAT çoklu bağlantı noktası delik açma                        |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simetrik NAT adım tahmini ve bağlantı noktası taraması             |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP eşzamanlı açma                                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Uygulama özel uzantıları                                           |

### `PeerEndpoint` ve `EndpointKind`

`EndpointKind`, `Direct`, `Relay`, `Ssh` veya `Custom(u8)` olup kontrol kanalını başlatan alt katman ağını temsil eder. `PeerEndpoint { kind, addr }` opak adres baytlarını saklar; `new(kind, addr)`, `direct`, `relay`, `ssh` oluşturmak için kullanılır; adres üst sınırı `MAX_ENDPOINT_LEN` (1024 bayt) şeklindedir.

### `ControlChannel`

Kurulmuş bir kontrol kanalının yalnızca dört eşzamansız yöntem uygulaması yeterlidir:

- `remote_endpoint()`: Karşı uç adresi.
- `send(&ControlMsg)`: Bir mesaj gönderir.
- `recv()`: Bir sonraki mesajı alır; kanal kapalıyken `Closed` döndürür.
- `close()`: Kanalı kapatır.

Dönen future `Send` kısıtı taşımaz; çekirdek başına iş parçacığı modeli doğrudan kullanabilir.

### Yük kodlama/kod çözme

- `encode_payload_vec(value)`: Doğrudan heap üzerinde kodlar; geçici tampon ihtiyacını ortadan kaldırır.
- `decode_payload::<T>(payload)`: Tam yükü çözer; sondaki baytları reddeder.

### Hatalar

`Error`, kodlama/kod çözme hatası `Codec`, G/Ç hatası `Io`, özel hata `Custom`, kanal kapalı `Closed`, uzunluk aşıldı `TooLarge`, mesaj türü uyuşmazlığı `UnexpectedKind { expected, got }` ve zaman aşımı `Timeout` durumlarını kapsar.
