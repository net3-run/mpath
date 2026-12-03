# ডিকাপলড কন্ট্রোল-প্লেন বার্তা

কন্ট্রোল-প্লেন বুটস্ট্র্যাপ ও সিগন্যালিং চ্যানেলের অ্যাবস্ট্রাকশন সংজ্ঞায়িত করে। উপররের স্তর কেবল `ControlMsg` এনভেলপ ও `PeerEndpoint` ঠিকানা পাঠায়/গ্রহণ করে; NAT, হোল পাঞ্চিং বা ডেটা-প্লেনের ধরন জানার প্রয়োজন নেই। অন্তর্নিহিত স্তরকে SSH, রিলে বা কাস্টম ট্রান্সপোর্টে বদলালেও প্রোটোকল স্তরের কোড অপরিবর্তিত থাকে।

বার্তাগুলো `kind`-এর অন্তর্গত নেমস্পেস অনুযায়ী রাউট করা হয়, `req_id` দিয়ে রিকোয়েস্ট ও রেসপন্স সংযুক্ত করা হয়; পেলোড যেকোনো [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) টাইপ বহন করতে পারে।

## ব্যবহার ও ইন্টারফেস

```rust
//! দুটি ইন-মেমরি কন্ট্রোল চ্যানেলের মধ্যে ControlMsg আদান-প্রদান এবং এন্ডপয়েন্ট ও পেলোডের এনকোড/ডিকোড প্রদর্শন করে।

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

// নো-অপ waker: ইন-মেমরি চ্যানেলের future সবসময় সঙ্গে সঙ্গে রেডি হয়
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: খালি ইমপ্লিমেন্টেশনের vtable data পয়েন্টার ডিরেফারেন্স করে না
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ইন-মেমরি চ্যানেল সাসপেন্ড হয় না"),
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

  // যেকোনো mpath-codec টাইপ কন্ট্রোল মেসেজ পেলোড হিসেবে এনকোড করা যায়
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

`ControlMsg { kind, req_id, payload }` হলো একমাত্র অন-ওয়্যার এনভেলপ। এনকোডিং হলো `[u16 kind | u32 req_id | varint দৈর্ঘ্য | payload]`; পেলোডের সর্বোচ্চ সীমা `MAX_MSG_PAYLOAD`（64 KiB）, সীমা ছাড়ালে ত্রুটি ফেরত দেয়।

`new(kind, req_id, payload)` বার্তা তৈরি করে; `in_namespace(&RangeInclusive<u16>)` যাচাই করে `kind` নির্দিষ্ট নেমস্পেসে পড়ে কি না।

### নেমস্পেস

| ধ্রুবক          | পরিসর           | ব্যবহার                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | সেশন হ্যান্ডশেক ও মাল্টিপাথ মেটাডেটা নেগোশিয়েশন       |
| `NS_PUNCH`      | 0x0100..=0x01FF | হোল পাঞ্চিং কনফিগ বিনিময় ও সিমালটেনিয়াস ওপেন সমন্বয় |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | কোন NAT মাল্টি-পোর্ট হোল পাঞ্চিং                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | সিমেট্রিক NAT স্টেপ প্রেডিকশন ও পোর্ট স্ক্যানিং        |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP সিমালটেনিয়াস ওপেন                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | অ্যাপ্লিকেশন কাস্টম এক্সটেনশন                          |

### `PeerEndpoint` ও `EndpointKind`

`EndpointKind` হলো `Direct`, `Relay`, `Ssh` বা `Custom(u8)`, যা কন্ট্রোল চ্যানেল বুটস্ট্র্যাপকারী অন্তর্নিহিত নেটওয়ার্ক নির্দেশ করে। `PeerEndpoint { kind, addr }` অস্বচ্ছ ঠিকানা বাইট সংরক্ষণ করে; নির্মাণের জন্য `new(kind, addr)`, `direct`, `relay`, `ssh` ব্যবহৃত হয়; ঠিকানার সর্বোচ্চ সীমা `MAX_ENDPOINT_LEN`（1024 বাইট）。

### `ControlChannel`

স্থাপিত কন্ট্রোল চ্যানেলকে কেবল চারটি অ্যাসিঙ্ক্রোনাস মেথড ইমপ্লিমেন্ট করতে হয়:

- `remote_endpoint()`: প্রতিপক্ষের ঠিকানা।
- `send(&ControlMsg)`: একটি বার্তা পাঠায়।
- `recv()`: পরবর্তী বার্তা গ্রহণ করে; চ্যানেল বন্ধ থাকলে `Closed` ফেরত দেয়।
- `close()`: চ্যানেল বন্ধ করে।

ফেরত দেওয়া future-এ `Send` বাউন্ড থাকে না; থ্রেড-পার-কোর মডেলে সরাসরি ব্যবহার করা যায়।

### পেলোড এনকোড/ডিকোড

- `encode_payload_vec(value)`: সরাসরি হিপে এনকোড করে, অস্থায়ী বাফার বাঁচায়।
- `decode_payload::<T>(payload)`: সম্পূর্ণ পেলোড ডিকোড করে, ট্রেইলিং বাইট প্রত্যাখ্যান করে।

### ত্রুটি

`Error` কভার করে কোডেক ত্রুটি `Codec`, I/O ত্রুটি `Io`, কাস্টম ত্রুটি `Custom`, চ্যানেল বন্ধ `Closed`, দৈর্ঘ্য সীমা ছাড়ানো `TooLarge`, বার্তার ধরন মেলেনি `UnexpectedKind { expected, got }` এবং টাইমআউট `Timeout`।
