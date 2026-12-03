# ئاجرىتىلغان كونترول تەرىپى ئۇچۇرلىرى

كونترول تەرىپىنىڭ قوزغىتىش ۋە سىگنال يوللىرى ئابستراكسىيىسىنى بەلگىلەيدۇ. ئۈستۈنكى قاتلام پەقەت `ControlMsg` كونۋېرتى ۋە `PeerEndpoint` ئادرېسىنى ئەۋەتىدۇ ۋە قوبۇل قىلىدۇ، NAT، تۆشۈك ئېچىش ياكى مەلۇمات تەرىپى تۈرىنى بىلىشى شەرت ئەمەس؛ ئاستىنقى قاتلامنى SSH، رېلېي ياكى ئۆزى بەلگىلىگەن يەتكۈزۈشكە ئالماشتۇرغاندا، كېلىشىم قاتلىمى كودى ئۆزگەرمەيدۇ。

ئۇچۇرلار `kind` تەۋە بولغان ئات بوشلۇقى بويىچە يوللىنىدۇ، `req_id` ئارقىلىق تەلەپ ۋە جاۋاب مۇناسىۋەتلەندۈرۈلىدۇ؛ يۈكلەمە ھەر قانداق [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) تۈرىنى كۆتۈرەلەيدۇ。

## ئىشلىتىش ۋە ئىنتېرفېيس

```rust
//! ئىككى خاتىرە ئىچىدىكى كونترول يولى ئارقىلىق ControlMsg ئالماشتۇرۇشنى، شۇنداقلا ئاخىر نۇقتا ۋە يۈكلەمىنى كودلاش ۋە كود ئېچىشنى كۆرسىتىدۇ.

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

// ھەرىكەتسىز waker：خاتىرە ئىچىدىكى يولنىڭ future ھەمىشە دەرھال تەييار بولىدۇ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: بوش ئىمپلىمېنتاتسىيەلىك vtable data كۆرسەتكۈچىنىڭ كۆرسىتىلگەن قىممىتىگە مۇراجىئەت قىلمايدۇ
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("خاتىرە ئىچىدىكى يول توختاپ قالمايدۇ"),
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

  // ھەر قانداق mpath-codec تۈرىنى كونترول ئۇچۇرى يۈكلەمىسى قىلىپ كودلىغىلى بولىدۇ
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

`ControlMsg { kind, req_id, payload }` تور ئۈستىدىكى بىردىنبىر كونۋېرت. كودلىنىشى `[u16 kind | u32 req_id | varint ئۇزۇنلۇقى | payload]`، يۈكلەمە چېكى `MAX_MSG_PAYLOAD`（64 KiB），چەكتىن ئاشسا خاتالىق قايتۇرىدۇ。

`new(kind, req_id, payload)` ئۇچۇر قۇرىدۇ؛ `in_namespace(&RangeInclusive<u16>)` `kind` نىڭ بەلگىلەنگەن ئات بوشلۇقىغا چۈشىدىغان-چۈشمەيدىغانلىقىنى ئېنىقلايدۇ。

### ئات بوشلۇقى

| تۇراقلىق        | ئارىلىق         | ئىشلىتىلىشى                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | سېسسىيە قول ئېلىشىش ۋە كۆپ يوللۇق مېتا-مەلۇمات كېلىشىشى              |
| `NS_PUNCH`      | 0x0100..=0x01FF | تۆشۈك ئېچىش سەپلىمىسى ئالماشتۇرۇش ۋە بىر ۋاقىتتا ئېچىشنى ماسلاشتۇرۇش |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | كونۇس شەكىللىك NAT كۆپ پورتلۇق تۆشۈك ئېچىش                           |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | سىممېترىك NAT باسقۇچلۇق ئالدىن مۆلچەرلەش ۋە پورت سىكانىرلاش          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP نى بىر ۋاقىتتا ئېچىش                                             |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ئەپ ئۆزى بەلگىلىگەن كېڭەيتىش                                         |

### `PeerEndpoint` ۋە `EndpointKind`

`EndpointKind` `Direct`، `Relay`، `Ssh` ياكى `Custom(u8)` بولۇپ، كونترول يولىنى قوزغىتىدىغان ئاستىنقى قاتلام تورنى كۆرسىتىدۇ. `PeerEndpoint { kind, addr }` شەفاف ئەمەس ئادرېس بايتلىرىنى ساقلايدۇ، `new(kind, addr)`، `direct`، `relay`، `ssh` قۇرۇش ئۈچۈن ئىشلىتىلىدۇ؛ ئادرېس چېكى `MAX_ENDPOINT_LEN`（1024 بايت）。

### `ControlChannel`

قۇرۇلغان كونترول يولى پەقەت تۆت ئاسىنخرونلۇق مېتودنى ئىمپلىمېنت قىلىشى كېرەك：

- `remote_endpoint()`：قارشى تەرەپ ئادرېسى。
- `send(&ControlMsg)`：بىر ئۇچۇر ئەۋەتىدۇ。
- `recv()`：كېيىنكى ئۇچۇرنى قوبۇل قىلىدۇ، يول تاقالغاندا `Closed` نى قايتۇرىدۇ。
- `close()`：يولنى تاقايدۇ。

قايتۇرۇلغان future `Send` چەكلىمىسىگە ئىگە ئەمەس، ھەر يادرولۇق تېما ئەندىزىسىدە بىۋاسىتە ئىشلىتىلسە بولىدۇ。

### يۈكلەمە كودلاش ۋە كود ئېچىش

- `encode_payload_vec(value)`：بىۋاسىتە heap ئۈستىدە كودلايدۇ، ۋاقىتلىق بۇفېرنى تېجەيدۇ。
- `decode_payload::<T>(payload)`：تولۇق يۈكلەمىنى كود ئېچىدۇ، ئاخىرقى ئارتىق بايتلارنى رەت قىلىدۇ。

### خاتالىق

`Error` كودلاش ۋە كود ئېچىش خاتالىقى `Codec`، I/O خاتالىقى `Io`، ئۆزى بەلگىلىگەن خاتالىق `Custom`، يول تاقىلىشى `Closed`، ئۇزۇنلۇق چەكتىن ئېشىشى `TooLarge`، ئۇچۇر تۈرى ماس كەلمەسلىكى `UnexpectedKind { expected, got }` ۋە ۋاقىت ئېشىشى `Timeout` نى ئۆز ئىچىگە ئالىدۇ。
