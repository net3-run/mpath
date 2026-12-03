# សារផ្នែកបញ្ជាដែលបានផ្ដាច់

កំណត់អរូបភាពនៃឆានែលចាប់ផ្ដើម និងឆានែលសញ្ញានៃផ្នែកបញ្ជា។ ស្រទាប់ខាងលើគ្រាន់តែផ្ញើ និងទទួលស្រោម `ControlMsg` និងអាសយដ្ឋាន `PeerEndpoint` ហើយមិនចាំបាច់ដឹងអំពី NAT ការធ្វើរន្ធតាម NAT ឬប្រភេទផ្នែកទិន្នន័យឡើយ។ នៅពេលប្តូរស្រទាប់ក្រោមទៅជា SSH រ៉េឡេ ឬការដឹកជញ្ជូនកំណត់ដោយខ្លួនឯង កូដស្រទាប់ពិធីការមិនផ្លាស់ប្តូរទេ។

សារត្រូវបាននាំផ្លូវតាមលំហឈ្មោះដែល `kind` ស្ថិតនៅ ហើយប្រើ `req_id` ដើម្បីភ្ជាប់សំណើជាមួយការឆ្លើយតប។ បន្ទុកអាចផ្ទុកប្រភេទ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ណាមួយក៏បាន។

## ការប្រើប្រាស់ និងចំណុចប្រទាក់

```rust
//! បង្ហាញឆានែលបញ្ជាក្នុងអង្គចងចាំចំនួនពីរផ្លាស់ប្តូរ ControlMsg និងអ៊ិនកូដ/ឌិកូដចំណុចចុង និងបន្ទុក។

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

// waker គ្មានប្រតិបត្តិការ៖ future របស់ឆានែលក្នុងអង្គចងចាំតែងតែរួចរាល់ភ្លាមៗ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable ដែលអនុវត្តទទេនឹងមិន dereference pointer data ឡើយ
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ឆានែលក្នុងអង្គចងចាំមិនព្យួរទេ"),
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

  // ប្រភេទ mpath-codec ណាមួយក៏អាចអ៊ិនកូដជាបន្ទុកសារបញ្ជាបាន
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

`ControlMsg { kind, req_id, payload }` គឺជាស្រោមតែមួយគត់លើខ្សែ។ ការអ៊ិនកូដគឺ `[u16 kind | u32 req_id | varint ប្រវែង | payload]` ដែលដែនកំណត់បន្ទុកគឺ `MAX_MSG_PAYLOAD`（64 KiB）ហើយប្រសិនបើលើសដែនកំណត់នឹងត្រឡប់កំហុស។

`new(kind, req_id, payload)` បង្កើតសារ។ `in_namespace(&RangeInclusive<u16>)` កំណត់ថាតើ `kind` ស្ថិតនៅក្នុងលំហឈ្មោះដែលបានកំណត់ឬអត់។

### លំហឈ្មោះ

| ថេរ             | ចន្លោះ          | គោលបំណង                                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | ការចាប់ដៃវគ្គ និងការចរចាទិន្នន័យមេតាពហុផ្លូវ                          |
| `NS_PUNCH`      | 0x0100..=0x01FF | ការផ្លាស់ប្តូរការកំណត់ការធ្វើរន្ធតាម NAT និងការសម្របសម្រួលបើកព្រមគ្នា |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | ការធ្វើរន្ធពហុច្រកលើ NAT រាងកោណ                                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | ការព្យាករជំហាន និងការស្កេនច្រកលើ NAT ស៊ីមេទ្រី                        |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | ការបើកព្រមគ្នាតាម TCP                                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ផ្នែកបន្ថែមកំណត់ដោយកម្មវិធី                                           |

### `PeerEndpoint` និង `EndpointKind`

`EndpointKind` មាន `Direct`、`Relay`、`Ssh` ឬ `Custom(u8)` ដែលតំណាងឱ្យបណ្តាញស្រទាប់ក្រោមសម្រាប់ចាប់ផ្ដើមឆានែលបញ្ជា។ `PeerEndpoint { kind, addr }` រក្សាទុកបៃអាសយដ្ឋានស្រអាប់ ហើយ `new(kind, addr)`、`direct`、`relay`、`ssh` ត្រូវបានប្រើដើម្បីសាងសង់។ ដែនកំណត់អាសយដ្ឋានគឺ `MAX_ENDPOINT_LEN`（1024 បៃ）។

### `ControlChannel`

ឆានែលបញ្ជាដែលបានបង្កើតរួចគ្រាន់តែត្រូវអនុវត្តមេតូដអសមកាលចំនួនបួន៖

- `remote_endpoint()`៖ អាសយដ្ឋានចំណុចចុងម្ខាងទៀត។
- `send(&ControlMsg)`៖ ផ្ញើសារមួយ។
- `recv()`៖ ទទួលសារបន្ទាប់ ហើយត្រឡប់ `Closed` នៅពេលឆានែលបិទ។
- `close()`៖ បិទឆានែល។

future ដែលត្រឡប់មកវិញមិនមានកំហិត `Send` ហើយគំរូខ្សែស្រឡាយក្នុងមួយស្នូលអាចប្រើបានដោយផ្ទាល់។

### ការអ៊ិនកូដ/ឌិកូដបន្ទុក

- `encode_payload_vec(value)`៖ អ៊ិនកូដដោយផ្ទាល់លើ heap ដោយចៀសវាងប្រើ buffer បណ្ដោះអាសន្ន។
- `decode_payload::<T>(payload)`៖ ឌិកូដបន្ទុកទាំងមូល ហើយបដិសេធបៃដែលនៅសល់ចុងក្រោយ។

### កំហុស

`Error` គ្របដណ្តប់កំហុសអ៊ិនកូដ/ឌិកូដ `Codec`、កំហុស I/O `Io`、កំហុសកំណត់ដោយខ្លួនឯង `Custom`、ការបិទឆានែល `Closed`、ប្រវែងលើសដែនកំណត់ `TooLarge`、ប្រភេទសារមិនត្រូវគ្នា `UnexpectedKind { expected, got }` និងការផុតកំណត់ពេល `Timeout`។
