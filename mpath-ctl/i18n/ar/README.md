# رسائل مستوى تحكم منفصلة الارتباط

يعرّف تجريدات لقنوات بدء تشغيل مستوى التحكم والإشارات. لا ترسل الطبقات العليا وتستقبل سوى مغلفات `ControlMsg` وعناوين `PeerEndpoint`، ولا يلزمها معرفة NAT أو اختراق NAT أو نوع مستوى البيانات؛ وعند استبدال الطبقة السفلية بـ SSH أو الترحيل أو نقل مخصص، يبقى رمز طبقة البروتوكول دون تغيير.

تُوجَّه الرسائل بحسب مساحة الاسم التي ينتمي إليها `kind`، ويُستخدم `req_id` لربط الطلبات بالاستجابات؛ ويمكن أن تحمل الحمولة أي نوع من [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## الاستخدام والواجهات

```rust
//! يوضح تبادل قناتي تحكم في الذاكرة لرسائل ControlMsg، وترميز نقاط النهاية والحمولات وفك ترميزها.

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

// مُوقظ waker لا ينفذ أي عمل: يكون future لقناة الذاكرة جاهزًا دائمًا على الفور
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: لا يقوم vtable ذو التنفيذ الفارغ بإلغاء الإشارة إلى مؤشر data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("لن تدخل قناة الذاكرة حالة الانتظار"),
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

  // يمكن ترميز أي نوع من mpath-codec كحمولة لرسالة تحكم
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

`ControlMsg { kind, req_id, payload }` هو المغلف الوحيد المنقول عبر الشبكة. يُرمَّز بالصيغة `[u16 kind | u32 req_id | varint الطول | payload]`، والحد الأقصى للحمولة هو `MAX_MSG_PAYLOAD` (64 KiB)، ويؤدي تجاوزه إلى إرجاع خطأ.

تُنشئ `new(kind, req_id, payload)` الرسالة؛ وتحدد `in_namespace(&RangeInclusive<u16>)` ما إذا كان `kind` يقع ضمن مساحة الاسم المحددة.

### مساحات الأسماء

| الثابت          | النطاق          | الغرض                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | مصافحة الجلسة والتفاوض على بيانات تعريف المسارات المتعددة |
| `NS_PUNCH`      | 0x0100..=0x01FF | تبادل إعدادات اختراق NAT وتنسيق الفتح المتزامن            |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | اختراق NAT متعدد المنافذ لـ NAT المخروطي                  |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | التنبؤ بالزيادة التدريجية ومسح المنافذ لـ NAT المتماثل    |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | الفتح المتزامن لـ TCP                                     |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | امتدادات مخصصة للتطبيق                                    |

### `PeerEndpoint` و`EndpointKind`

يكون `EndpointKind` أحد `Direct` أو `Relay` أو `Ssh` أو `Custom(u8)`، ويمثل الشبكة السفلية التي تبدأ قناة التحكم. يحفظ `PeerEndpoint { kind, addr }` بايتات عنوان معتمة، وتُستخدم `new(kind, addr)` و`direct` و`relay` و`ssh` للإنشاء؛ والحد الأقصى لطول العنوان هو `MAX_ENDPOINT_LEN` (1024 بايت).

### `ControlChannel`

لا تحتاج قناة التحكم المُنشأة إلا إلى تنفيذ أربع طرق غير متزامنة:

- `remote_endpoint()`: عنوان الطرف البعيد.
- `send(&ControlMsg)`: إرسال رسالة واحدة.
- `recv()`: استقبال الرسالة التالية، وإرجاع `Closed` عند إغلاق القناة.
- `close()`: إغلاق القناة.

لا تفرض future المُعادة قيد `Send`، لذا يمكن استخدامها مباشرة في نموذج خيط لكل نواة.

### ترميز الحمولة وفك ترميزها

- `encode_payload_vec(value)`: الترميز مباشرة في ذاكرة الكومة، دون الحاجة إلى مخزن مؤقت.
- `decode_payload::<T>(payload)`: فك ترميز الحمولة كاملة، مع رفض أي بايتات زائدة في النهاية.

### الأخطاء

يشمل `Error` أخطاء الترميز وفك الترميز `Codec`، وأخطاء I/O‏ `Io`، والأخطاء المخصصة `Custom`، وإغلاق القناة `Closed`، وتجاوز الحد الأقصى للطول `TooLarge`، وعدم تطابق نوع الرسالة `UnexpectedKind { expected, got }`، وانتهاء المهلة `Timeout`.
