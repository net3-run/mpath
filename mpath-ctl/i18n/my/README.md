# ခွဲထွက်ထားသော ထိန်းချုပ်မျက်နှာပြင် မက်ဆေ့ချ်များ

ထိန်းချုပ်မျက်နှာပြင် စတင်ခြင်းနှင့် အချက်ပြလိုင်း အနှစ်ချုပ်ကို သတ်မှတ်သည်။ အပေါ်လွှာသည် `ControlMsg` စာအိတ်နှင့် `PeerEndpoint` လိပ်စာများကို ပို့ခြင်းနှင့် လက်ခံခြင်းသာ ပြုလုပ်ပြီး NAT၊ အပေါက်ဖောက်ခြင်း သို့မဟုတ် ဒေတာမျက်နှာပြင် အမျိုးအစားများကို နားလည်ရန် မလိုအပ်ပါ။ အောက်ခြေလွှာကို SSH၊ ကြားခံ သို့မဟုတ် စိတ်ကြိုက်ပို့ဆောင်မှုအဖြစ် ပြောင်းလဲသောအခါ ပရိုတိုကောလွှာ ကုဒ်များ မပြောင်းလဲပါ။

မက်ဆေ့ချ်များကို `kind` ပိုင်ဆိုင်သော အမည်နေရာအလိုက် လမ်းကြောင်းချပြီး `req_id` ဖြင့် တောင်းဆိုမှုနှင့် တုံ့ပြန်မှုကို ဆက်စပ်သည်။ ဝန်ဆောင်မှုသည် မည်သည့် [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) အမျိုးအစားကိုမဆို ထမ်းဆောင်နိုင်သည်။

## အသုံးပြုခြင်းနှင့် အင်တာဖေ့စ်

```rust
//! ControlMsg များကို လဲလှယ်သော မမ်မိုရီ ထိန်းချုပ်လိုင်း နှစ်ခုကို သရုပ်ပြပြီး ကွန်းဒ်ပွိုင့်နှင့် ဝန်ဆောင်မှုကို ကုဒ်လုပ်ခြင်း/ကုဒ်ဖြည်ခြင်း ပြုလုပ်သည်။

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

// လုပ်ဆောင်ချက်မရှိသော waker- မမ်မိုရီလိုင်း၏ future သည် အမြဲတမ်း ချက်ချင်း အသင့်ဖြစ်နေသည်
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY- အလွတ်အကောင်အထည်ဖော်မှု vtable သည် data ညွှန်ပြချက်ကို ရည်ညွှန်းဖျက်ခြင်း မပြုပါ
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("မမ်မိုရီလိုင်းသည် ဆိုင်းငံ့မည်မဟုတ်ပါ"),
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

  // မည်သည့် mpath-codec အမျိုးအစားမဆို ထိန်းချုပ်မက်ဆေ့ချ် ဝန်ဆောင်မှုအဖြစ် ကုဒ်လုပ်နိုင်သည်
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

`ControlMsg { kind, req_id, payload }` သည် တစ်ခုတည်းသော ဝိုင်ယာပေါ်ရှိ စာအိတ်ဖြစ်သည်။ ကုဒ်လုပ်ပုံမှာ `[u16 kind | u32 req_id | varint အရှည် | payload]` ဖြစ်ပြီး ဝန်ဆောင်မှု အများဆုံးကန့်သတ်ချက်မှာ `MAX_MSG_PAYLOAD`（64 KiB）ဖြစ်ကာ ကန့်သတ်ချက်ကျော်လွန်ပါက အမှားကို ပြန်ပေးသည်။

`new(kind, req_id, payload)` သည် မက်ဆေ့ချ်ကို တည်ဆောက်သည်။ `in_namespace(&RangeInclusive<u16>)` သည် `kind` သည် သတ်မှတ်ထားသော အမည်နေရာတွင် ရှိ/မရှိ စစ်ဆေးသည်။

### အမည်နေရာ

| ကိန်းသေ         | အကွာအဝေး        | အသုံးပြုမှု                                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | စက်ရှင်လက်ဆွဲနှုတ်ဆက်ခြင်းနှင့် လမ်းကြောင်းစုံ မက်တာဒေတာ ညှိနှိုင်းခြင်း             |
| `NS_PUNCH`      | 0x0100..=0x01FF | အပေါက်ဖောက်ခြင်း ဖွဲ့စည်းမှု လဲလှယ်ခြင်းနှင့် တစ်ပြိုင်နက်ဖွင့်ခြင်း ညှိနှိုင်းခြင်း |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | ကုန်းထောင့် NAT ပို့တ်စုံ အပေါက်ဖောက်ခြင်း                                           |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | ထပ်တူကျ NAT အဆင့်လိုက် ခန့်မှန်းခြင်းနှင့် ပို့တ်စကန်ဖတ်ခြင်း                        |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP တစ်ပြိုင်နက်ဖွင့်ခြင်း                                                           |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | အပလီကေးရှင်း စိတ်ကြိုက် တိုးချဲ့မှု                                                  |

### `PeerEndpoint` နှင့် `EndpointKind`

`EndpointKind` သည် `Direct`၊ `Relay`၊ `Ssh` သို့မဟုတ် `Custom(u8)` ဖြစ်ပြီး ထိန်းချုပ်လိုင်း စတင်ရာ အောက်ခြေကွန်ရက်ကို ကိုယ်စားပြုသည်။ `PeerEndpoint { kind, addr }` သည် ဖောက်ထွင်းမမြင်နိုင်သော လိပ်စာဘိုက်များကို သိမ်းဆည်းသည်။ `new(kind, addr)`၊ `direct`၊ `relay`၊ `ssh` တို့ကို တည်ဆောက်ရန် အသုံးပြုပြီး လိပ်စာ အများဆုံးကန့်သတ်ချက်မှာ `MAX_ENDPOINT_LEN`（1024 ဘိုက်）ဖြစ်သည်။

### `ControlChannel`

တည်ထောင်ပြီးသော ထိန်းချုပ်လိုင်းသည် အချိန်မတိုင်း (အဆင်ခရိုနပ်စ်) နည်းလမ်းလေးခုကိုသာ အကောင်အထည်ဖော်ရန် လိုအပ်သည်：

- `remote_endpoint()`：ဆက်သွယ်ဘက် လိပ်စာ။
- `send(&ControlMsg)`：မက်ဆေ့ချ်တစ်ခုကို ပို့သည်။
- `recv()`：နောက်မက်ဆေ့ချ်တစ်ခုကို လက်ခံသည်၊ လိုင်းပိတ်သွားသောအခါ `Closed` ကို ပြန်ပေးသည်။
- `close()`：လိုင်းကို ပိတ်သည်။

ပြန်ပေးသော future သည် `Send` ကန့်သတ်ချက် မပါဝင်ပါ၊ သီးခြား ကွန်းတစ်ခုစီ မော်ဒယ်တွင် တိုက်ရိုက် အသုံးပြုနိုင်သည်။

### ဝန်ဆောင်မှု ကုဒ်လုပ်ခြင်း/ကုဒ်ဖြည်ခြင်း

- `encode_payload_vec(value)`：ဟိပ်ပေါ်တွင် တိုက်ရိုက် ကုဒ်လုပ်ပြီး ယာယီကြားခံကို ချွေတာသည်။
- `decode_payload::<T>(payload)`：ဝန်ဆောင်မှု အပြည့်အစုံကို ကုဒ်ဖြည်ပြီး နောက်လိုက်ဘိုက်များကို ငြင်းပယ်သည်။

### အမှား

`Error` သည် ကုဒ်လုပ်ခြင်း/ကုဒ်ဖြည်ခြင်း အမှား `Codec`၊ I/O အမှား `Io`၊ စိတ်ကြိုက် အမှား `Custom`၊ လိုင်းပိတ်ခြင်း `Closed`၊ အရှည် ကန့်သတ်ချက်ကျော်လွန်ခြင်း `TooLarge`၊ မက်ဆေ့ချ် အမျိုးအစား မကိုက်ညီခြင်း `UnexpectedKind { expected, got }` နှင့် အချိန်ကုန်ဆုံးခြင်း `Timeout` တို့ကို ဖုံးလွှမ်းသည်။
