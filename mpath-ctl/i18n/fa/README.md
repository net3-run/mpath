# پیام‌های کنترل‌پلن تفکیک‌شده

تعریف انتزاع راه‌اندازی کنترل‌پلن و کانال سیگنالینگ. لایه بالایی فقط پاکت `ControlMsg` و آدرس `PeerEndpoint` را می‌فرستد و دریافت می‌کند و لازم نیست NAT، سوراخ‌کاری یا نوع دیتاپلین را بداند؛ هنگام تعویض لایه زیرین با SSH، رله یا انتقال سفارشی، کد لایه پروتکل تغییر نمی‌کند.

پیام‌ها بر اساس فضای نامی که `kind` به آن تعلق دارد مسیریابی می‌شوند و با `req_id` درخواست و پاسخ به هم مرتبط می‌شوند؛ بار می‌تواند هر نوع [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) را حمل کند.

## استفاده و رابط

```rust
//! تبادل ControlMsg بین دو کانال کنترل درون‌حافظه‌ای و کدگذاری/کدگشایی endpointها و بار را نشان می‌دهد.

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

// waker بدون عملیات: future کانال درون‌حافظه‌ای همیشه بلافاصله آماده است
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable پیاده‌سازی خالی هرگز اشاره‌گر data را dereference نمی‌کند
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("کانال درون‌حافظه‌ای هرگز معلق نمی‌شود"),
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

  // هر نوع mpath-codec را می‌توان به‌عنوان بار پیام کنترل کدگذاری کرد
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

`ControlMsg { kind, req_id, payload }` تنها پاکت روی سیم است. به صورت `[u16 kind | u32 req_id | varint طول | payload]` کدگذاری می‌شود، حداکثر بار `MAX_MSG_PAYLOAD` (64 KiB) است و در صورت تجاوز از حد، خطا برمی‌گرداند.

`new(kind, req_id, payload)` پیام را می‌سازد؛ `in_namespace(&RangeInclusive<u16>)` بررسی می‌کند که آیا `kind` در فضای نام مشخص‌شده قرار می‌گیرد.

### فضای نام

| ثابت            | بازه            | کاربرد                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | دست‌دهی نشست و مذاکره فراداده چندمسیره               |
| `NS_PUNCH`      | 0x0100..=0x01FF | تبادل پیکربندی سوراخ‌کاری و هماهنگی باز کردن هم‌زمان |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | سوراخ‌کاری چندپورتی NAT مخروطی                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | پیش‌بینی گام‌به‌گام NAT متقارن و پویش پورت           |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | باز کردن هم‌زمان TCP                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | افزونه‌های سفارشی برنامه                             |

### `PeerEndpoint` و `EndpointKind`

`EndpointKind` می‌تواند `Direct`، `Relay`، `Ssh` یا `Custom(u8)` باشد که شبکه زیرین راه‌اندازی کانال کنترل را نشان می‌دهد. `PeerEndpoint { kind, addr }` بایت‌های آدرس مبهم را نگه می‌دارد، `new(kind, addr)`، `direct`، `relay` و `ssh` برای ساخت استفاده می‌شوند؛ حداکثر طول آدرس `MAX_ENDPOINT_LEN` (1024 بایت) است.

### `ControlChannel`

کانال کنترل برقرارشده فقط باید چهار متد async را پیاده‌سازی کند:

- `remote_endpoint()`: آدرس همتا.
- `send(&ControlMsg)`: یک پیام می‌فرستد.
- `recv()`: پیام بعدی را دریافت می‌کند و هنگام بسته شدن کانال `Closed` را برمی‌گرداند.
- `close()`: کانال را می‌بندد.

future برگشتی قید `Send` ندارد، مدل thread-per-core می‌تواند مستقیماً از آن استفاده کند.

### کدگذاری/کدگشایی بار

- `encode_payload_vec(value)`: مستقیماً روی heap کدگذاری می‌کند و نیازی به بافر موقت ندارد.
- `decode_payload::<T>(payload)`: بار کامل را کدگشایی می‌کند و بایت‌های دنباله را رد می‌کند.

### خطا

`Error` خطاهای کدگذاری/کدگشایی `Codec`، خطای I/O `Io`، خطای سفارشی `Custom`، بسته شدن کانال `Closed`، تجاوز از حد طول `TooLarge`، عدم تطابق نوع پیام `UnexpectedKind { expected, got }` و وقفه `Timeout` را پوشش می‌دهد.
