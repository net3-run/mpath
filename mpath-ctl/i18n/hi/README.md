# विभक्त नियंत्रण-समतल संदेश

नियंत्रण-समतल प्रारंभ और सिग्नलिंग चैनल का अमूर्त-मॉडल परिभाषित करता है। ऊपरी स्तर केवल `ControlMsg` एनवेलॉप और `PeerEndpoint` पता प्रेषित-प्राप्त करता है, NAT, पोर्ट-पंचिंग या डेटा-समतल प्रकार के बारे में जानकारी की आवश्यकता नहीं; जब नीचे की तह को SSH, रिले या कस्टम ट्रांसमिशन में बदला जाए, प्रोटोकॉल-स्तर का कोड अपरिवर्तित रहता है।

संदेश `kind` से संबंधित नामांतर के अनुसार राउट किए जाते हैं, `req_id` से अनुरोध और प्रतिक्रिया का संबंध स्थापित होता है; पेलोड में कोई भी [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) प्रकार वहन कर सकता है।

## उपयोग और इंटरफ़ेस

```rust
//! दो इन-मेमोरी नियंत्रण चैनलों के बीच ControlMsg का आदान-प्रदान तथा एंडपॉइंट और पेलोड का एन्कोड/डिकोड प्रदर्शित करता है।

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

// no-op waker: इन-मेमोरी चैनल का future हमेशा तुरंत तैयार रहता है
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: खाली कार्यान्वयन का vtable data संकेतक को डीरिफरेंस नहीं करता
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("इन-मेमोरी चैनल लंबित नहीं होता"),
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

  // कोई भी mpath-codec प्रकार नियंत्रण-संदेश पेलोड के रूप में एन्कोड किया जा सकता है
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

`ControlMsg { kind, req_id, payload }` एकमात्र ऑनलाइन एनवेलॉप है। एन्कोडिंग `[u16 kind | u32 req_id | varint लंबाई | payload]` होती है, पेलोड सीमा `MAX_MSG_PAYLOAD` (64 KiB), सीमा से ऊपर जाने पर त्रुटि लौटती है।

`new(kind, req_id, payload)` से संदेश का निर्माण; `in_namespace(&RangeInclusive<u16>)` से जाँच कि `kind` निर्दिष्ट नामांतर में आता है या नहीं।

### नामांतर

| स्थिरांक        | अंतराल          | उपयोग                                                  |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | सत्र हथकड़ी और मल्टी-पाथ मेटाडेटा समापन                |
| `NS_PUNCH`      | 0x0100..=0x01FF | पोर्ट-पंचिंग विन्यास आदान-प्रदान और एकसमय खुलने समन्वय |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | कॉनिक NAT मल्टी-पोर्ट पंचिंग                           |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | सममित NAT चरण-अनुमान और पोर्ट स्कैनिंग                 |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP एकसमय खुलना                                        |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ऐप्लिकेशन कस्टम विस्तार                                |

### `PeerEndpoint` और `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` या `Custom(u8)` होता है, जो नियंत्रण चैनल शुरू करने वाली मूल नेटवर्क को दर्शाता है। `PeerEndpoint { kind, addr }` अमूर्त पता बाइट संग्रहित करता है, `new(kind, addr)`, `direct`, `relay`, `ssh` से निर्माण; पता सीमा `MAX_ENDPOINT_LEN` (1024 बाइट)।

### `ControlChannel`

एक स्थापित नियंत्रण चैनल केवल चार async विधियों को कार्यान्वित करना आवश्यक है:

- `remote_endpoint()`: प्रतिपक्ष का पता।
- `send(&ControlMsg)`: एक संदेश भेजें।
- `recv()`: अगला संदेश प्राप्त करें, चैनल बंद होने पर `Closed` लौटे।
- `close()`: चैनल बंद करें।

लौटने वाला future `Send` प्रतिबद्धता नहीं रखता, थ्रेड-प्रति-कोर मॉडल सीधे उपयोग कर सकता है।

### पेलोड एन्कोडिंग/डिकोडिंग

- `encode_payload_vec(value)`: सीधे हीप पर एन्कोडिंग, अंतरिम बफर से बचत।
- `decode_payload::<T>(payload)`: पूर्ण पेलोड डिकोड, अनुवर्ती बाइट अस्वीकार।

### त्रुटियाँ

`Error` में एनकोडिंग/डिकोडिंग त्रुटि `Codec`, I/O त्रुटि `Io`, कस्टम त्रुटि `Custom`, चैनल बंद `Closed`, लंबाई सीमा `TooLarge`, संदेश प्रकार असंगति `UnexpectedKind { expected, got }` और समयसीमा `Timeout` शामिल हैं।
