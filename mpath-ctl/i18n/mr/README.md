# डिकपल्ड कंट्रोल-प्लेन संदेश

कंट्रोल-प्लेन स्टार्टअप आणि सिग्नलिंग चॅनेलचे अमूर्तन परिभाषित करते. वरचा स्तर फक्त `ControlMsg` एन्व्हेलप आणि `PeerEndpoint` पत्ते पाठवतो व घेतो; त्याला NAT, होल पंचिंग किंवा डेटा-प्लेन प्रकार समजण्याची गरज नसते; खालचा स्तर SSH, रिले किंवा कस्टम ट्रान्सपोर्टमध्ये बदलला तरी प्रोटोकॉल स्तराचा कोड बदलत नाही.

संदेश `kind` च्या नेमस्पेसनुसार राउट केले जातात आणि `req_id` वापरून विनंती व प्रतिसाद जोडले जातात; पेलोड कोणताही [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) प्रकार वाहू शकतो.

## वापर आणि इंटरफेस

```rust
//! दोन इन-मेमरी कंट्रोल चॅनेलमधून ControlMsg ची देवाणघेवाण आणि एंडपॉइंट व पेलोडचे एन्कोड/डिकोड दाखवते.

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

// नो-ऑप waker: इन-मेमरी चॅनेलचे future नेहमी लगेच तयार असते
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: रिकाम्या अंमलबजावणीचा vtable data पॉइंटर डिरेफरेन्स करत नाही
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("इन-मेमरी चॅनेल कधीही प्रलंबित राहत नाही"),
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

  // कोणताही mpath-codec प्रकार कंट्रोल संदेशाच्या पेलोडमध्ये एन्कोड केला जाऊ शकतो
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

`ControlMsg { kind, req_id, payload }` हा एकमेव वायर एन्व्हेलप आहे. तो `[u16 kind | u32 req_id | varint लांबी | payload]` असा एन्कोड होतो; पेलोडची कमाल मर्यादा `MAX_MSG_PAYLOAD` (64 KiB) आहे, आणि मर्यादा ओलांडल्यास त्रुटी परत येते.

`new(kind, req_id, payload)` संदेश तयार करते; `in_namespace(&RangeInclusive<u16>)` दिलेल्या नेमस्पेसच्या श्रेणीत `kind` येतो का हे ठरवते.

### नेमस्पेस

| स्थिरांक        | श्रेणी          | उपयोग                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | सेशन हँडशेक आणि मल्टीपाथ मेटाडेटा वाटाघाटी                     |
| `NS_PUNCH`      | 0x0100..=0x01FF | होल-पंचिंग कॉन्फिगरेशनची देवाणघेवाण आणि सिमल्टेनियस ओपन समन्वय |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | कोन NAT मल्टी-पोर्ट होल-पंचिंग                                 |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | सिमेट्रिक NAT स्टेप प्रेडिक्शन आणि पोर्ट स्कॅनिंग              |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP सिमल्टेनियस ओपन                                            |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | अॅप्लिकेशन कस्टम विस्तार                                       |

### `PeerEndpoint` आणि `EndpointKind`

`EndpointKind` हे `Direct`, `Relay`, `Ssh` किंवा `Custom(u8)` असते आणि कंट्रोल चॅनेल सुरू करणारे अंतर्निहित नेटवर्क दर्शवते. `PeerEndpoint { kind, addr }` अपारदर्शक पत्ता बाइट्स साठवते; `new(kind, addr)`, `direct`, `relay`, `ssh` रचनेसाठी वापरले जातात; पत्त्याची कमाल मर्यादा `MAX_ENDPOINT_LEN` (1024 बाइट्स) आहे.

### `ControlChannel`

स्थापित झालेल्या कंट्रोल चॅनेलला फक्त चार असिंक्रोनस पद्धती लागू कराव्या लागतात:

- `remote_endpoint()`: पीअरचा पत्ता.
- `send(&ControlMsg)`: एक संदेश पाठवते.
- `recv()`: पुढील संदेश प्राप्त करते; चॅनेल बंद असल्यास `Closed` परत करते.
- `close()`: चॅनेल बंद करते.

परत मिळणाऱ्या future वर `Send` बंधन नाही; थ्रेड-प्रति-कोर मॉडेलमध्ये ते थेट वापरता येते.

### पेलोड एन्कोडिंग/डिकोडिंग

- `encode_payload_vec(value)`: थेट हीपवर एन्कोड करते आणि तात्पुरता बफर टाळते.
- `decode_payload::<T>(payload)`: संपूर्ण पेलोड डिकोड करते आणि शेवटी उरलेले बाइट्स नाकारते.

### त्रुटी

`Error` मध्ये कोडेक त्रुटी `Codec`, I/O त्रुटी `Io`, कस्टम त्रुटी `Custom`, चॅनेल बंद `Closed`, लांबी मर्यादेपेक्षा जास्त `TooLarge`, संदेश प्रकार जुळत नाही `UnexpectedKind { expected, got }` आणि टाइमआउट `Timeout` यांचा समावेश होतो.
