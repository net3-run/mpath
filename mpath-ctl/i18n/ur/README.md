# علیحدہ شدہ کنٹرول پلین پیغامات

کنٹرول پلین کی بوٹ اسٹریپنگ اور سگنلنگ چینل کی تجریدات متعین کرتا ہے۔ بالائی تہیں صرف `ControlMsg` لفافے اور `PeerEndpoint` پتے بھیجتی اور وصول کرتی ہیں؛ انہیں NAT، ہول پنچنگ یا ڈیٹا پلین کی قسم جاننے کی ضرورت نہیں ہوتی۔ بنیادی تہہ کو SSH، ریلے یا حسب ضرورت ٹرانسپورٹ سے تبدیل کرنے پر بھی پروٹوکول تہہ کا کوڈ یکساں رہتا ہے۔

پیغامات کو `kind` کے تابع نیم اسپیس کے مطابق روٹ کیا جاتا ہے، اور `req_id` درخواستوں اور جوابات کو آپس میں منسلک کرتا ہے؛ پے لوڈ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کی کسی بھی قسم کو سمیٹ سکتا ہے۔

## استعمال اور انٹرفیس

```rust
//! دو میموری کنٹرول چینلز کے ذریعے ControlMsg کے تبادلے، اور اینڈ پوائنٹس و پے لوڈ کی انکوڈنگ و ڈی کوڈنگ کا مظاہرہ کرتا ہے۔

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

// نو آپ waker: میموری چینل کا future ہمیشہ فوراً تیار ہوتا ہے
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: خالی نفاذ والا vtable، data پوائنٹر کو ڈی ریفرنس نہیں کرتا
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("میموری چینل کبھی معطل نہیں ہوتا"),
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

  // mpath-codec کی کسی بھی قسم کو کنٹرول میسج کے پے لوڈ کے طور پر انکوڈ کیا جا سکتا ہے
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

`ControlMsg { kind, req_id, payload }` وائر پر استعمال ہونے والا واحد لفافہ ہے۔ اس کی انکوڈنگ `[u16 kind | u32 req_id | varint لمبائی | payload]` ہے، پے لوڈ کی زیادہ سے زیادہ حد `MAX_MSG_PAYLOAD` (64 KiB) ہے، اور حد سے تجاوز پر خرابی واپس کی جاتی ہے۔

`new(kind, req_id, payload)` پیغام تیار کرتا ہے؛ `in_namespace(&RangeInclusive<u16>)` یہ طے کرتا ہے کہ `kind` متعین نیم اسپیس میں آتا ہے یا نہیں۔

### نیم اسپیسز

| مستقل           | وقفہ            | مقصد                                                         |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | سیشن ہینڈ شیک اور ملٹی پاتھ میٹا ڈیٹا کی گفت و شنید          |
| `NS_PUNCH`      | 0x0100..=0x01FF | ہول پنچنگ کنفیگریشن کا تبادلہ اور بیک وقت کھولنے کی ہم آہنگی |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | کون NAT میں متعدد پورٹس کی ہول پنچنگ                         |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | سمٹریک NAT میں تدریجی پیشگوئی اور پورٹ اسکیننگ               |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP کا بیک وقت کھلنا                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ایپلیکیشن کی حسب ضرورت توسیعات                               |

### `PeerEndpoint` اور `EndpointKind`

`EndpointKind` کی قسم `Direct`، `Relay`، `Ssh` یا `Custom(u8)` ہوتی ہے، جو کنٹرول چینل کی بوٹ اسٹریپنگ کے لیے استعمال ہونے والے بنیادی نیٹ ورک کی نشاندہی کرتی ہے۔ `PeerEndpoint { kind, addr }` غیر شفاف ایڈریس بائٹس محفوظ کرتا ہے، اور `new(kind, addr)`، `direct`، `relay`، `ssh` اس کی تعمیر کے لیے استعمال ہوتے ہیں؛ ایڈریس کی زیادہ سے زیادہ حد `MAX_ENDPOINT_LEN` (1024 بائٹس) ہے۔

### `ControlChannel`

قائم شدہ کنٹرول چینل کو صرف چار اسینک طریقے نافذ کرنے ہوتے ہیں:

- `remote_endpoint()`: دوسری طرف کا پتہ۔
- `send(&ControlMsg)`: ایک پیغام بھیجتا ہے۔
- `recv()`：اگلا میسج وصول کرتا ہے، چینل بند ہونے پر `Closed` واپس آتا ہے۔
- `close()`: چینل بند کرتا ہے۔

واپس آنے والا future `Send` قید کے بغیر ہوتا ہے، تھریڈ فی کور ماڈل میں براہِ راست استعمال کیا جا سکتا ہے۔

### پے لوڈ انکوڈنگ و ڈی کوڈنگ

- `encode_payload_vec(value)`: سیدھے ہیب پر انکوڈ کرتا ہے، عارضی بفر کی ضرورت ختم کر دیتا ہے۔
- `decode_payload::<T>(payload)`: مکمل پے لوڈ کا ڈی کوڈ کرتا ہے، آخری بائٹس کو مسترد کرتا ہے۔

### خرابیاں

`Error` میں انکوڈنگ/ڈی کوڈنگ خرابی `Codec`، I/O خرابی `Io`، حسب ضرورت خرابی `Custom`، چینل بند ہونا `Closed`، لمبائی کی حد سے تجاوز `TooLarge`، پیغام کی قسم کا عدم تناسب `UnexpectedKind { expected, got }` اور ٹائم آؤٹ `Timeout` شامل ہیں۔
