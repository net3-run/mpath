# پەیامەکانی ڕووکاری کۆنترۆلی جیاکراوە

چوارچێوەی دەستپێکردنی ڕووکاری کۆنترۆل و کاناڵی سیگناڵینگ وەسف دەکات. قۆناغی سەروو تەنیا سەرچووکەی `ControlMsg` و ناونیشانی `PeerEndpoint` دەنێرێت و وەردەگرێت، پێویست بە ناساندنی NAT، شێڵکردنەوە یان جۆری ڕووکاری داتا نییە؛ کاتێک قۆناغی ژێرەوە بە SSH، ڕیلەی یان گەیاندنی تایبەت دەگۆڕدرێت، کۆدی قۆناغی پرۆتۆکۆل بێگۆڕ دەمێنێتەوە.

پەیامەکان بە بڕگەنامەی `kind` بڕگە دەکرێن، بە `req_id` داواکاری و وەڵام پەیوەند دەکرێن؛ بار دەتوانێت هەر جۆرێکی [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) بخاتە ناو.

## بەکارهێنان و ڕووکار

```rust
//! نموونەی ئەو دوو کاناڵی بیرەوەری کۆنترۆلەی پەیامەکانی ControlMsg دەگۆڕن و سەرچووکەی ناونیشان و بار دەڕێنن و دەخوێننەوە.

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

// واکێر بێکاری: فیوچەری کاناڵی بیرەوەری هەمیشە یەکسەر ئامادەیە
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ڕووکاری valtableی بەتاڵ ئاماژەی data پاشەکەوت ناکات
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("کاناڵی بیرەوەری نایگرێتەوە"),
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

  // هەر جۆرێکی mpath-codec دەتوانێت وەک باری پەیامی کۆنترۆل کۆد بکرێت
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

`ControlMsg { kind, req_id, payload }` سەرچووکەی تاکە یەکەمە لەسەر ئینتەرنێت. کۆدکردنی `[u16 kind | u32 req_id | varint ڕێژ | payload]`، سەرووچاکی بار `MAX_MSG_PAYLOAD` (64 KiB)، زۆرکردن کێشەی دەگەڕێنێتەوە.

`new(kind, req_id, payload)` پەیام دروست دەکات؛ `in_namespace(&RangeInclusive<u16>)` دڵنیا دەکاتەوە کە `kind` لە بڕگەنامەی دیاریکراودا هەیە.

### بڕگەنامەکان

| کۆنستانت        | مەودا           | بەکار                                                 |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | دەستیگرتنی سەشن و قسەکردنی میداتای ڕێڕەوەی چەو        |
| `NS_PUNCH`      | 0x0100..=0x01FF | گۆڕینەوەی سیستەمی شێڵکردنەوە و هاوبەشی کردنەوەی هاوڕێ |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | شێڵکردنەوەی پۆرتە زۆرەکانی NATی قۆنی                  |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | پێشبەندی هەنگاوەکان و پەتاگەڕانی پۆرتی NATی هاوسەنگ   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | کردنەوەی هاوڕێی TCP                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | فراوانکردنی تایبەتی ئەپلیکەیشن                        |

### `PeerEndpoint` و `EndpointKind`

`EndpointKind` یەکێکە لە `Direct`، `Relay`، `Ssh` یان `Custom(u8)`، کە ڕووکاری ژێرینی دەستپێکردنی کاناڵی کۆنترۆل نیشان دەدات. `PeerEndpoint { kind, addr }` بایتەکانی ناونیشانی نەڕوون هەڵدەگرێت، `new(kind, addr)`، `direct`، `relay`، `ssh` بۆ دروستکردن بەکاردێن؛ سەرووچاکی ناونیشان `MAX_ENDPOINT_LEN` (1024 بایت).

### `ControlChannel`

کاناڵی کۆنترۆلی دروستکراو تەنیا چوار ڕووکاری ئاسینکرۆنی جێبەجێ دەکات:

- `remote_endpoint()`: ناونیشانی بەرامبەر.
- `send(&ControlMsg)`: ناردنی یەک پەیام.
- `recv()`: وەرگرتنی پەیامی داهاتوو، کاتێک کاناڵ داخراوە `Closed` دەگەڕێنێتەوە.
- `close()`: داخستنی کاناڵ.

فیوچەری گەڕاو بە سنووری `Send` نییە، مۆدێڵی ڕووم و هەر کەرە دەتوانێت ڕاستەوخۆ بیخوێنێتەوە.

### کۆدکردن و خوێندنەوەی بار

- `encode_payload_vec(value)`: ڕاستەوخۆ لەسەر هیپ کۆد دەکات، پاتەی کاتی کەم دەکاتەوە.
- `decode_payload::<T>(payload)`: بارە تەواوە دەخوێنێتەوە، پیتەکانی دوایین ڕەت دەکاتەوە.

### کێشەکان

`Error` ئەوانە کێشەکان دابەش دەکات: کێشەی کۆدکردن `Codec`، کێشەی I/O `Io`، کێشەی تایبەت `Custom`، داخستنی کاناڵ `Closed`، زۆرکردنی ڕێژ `TooLarge`، جۆری پەیام نەگونجاو `UnexpectedKind { expected, got }` و کەن `Timeout`.
