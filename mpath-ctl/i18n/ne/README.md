# डिकपल गरिएका कन्ट्रोल प्लेन सन्देशहरू

कन्ट्रोल प्लेन स्टार्टअप र सिग्नलिङ च्यानलको एब्स्ट्र्याक्सन परिभाषित गर्दछ। माथिल्लो तहले केवल `ControlMsg` इन्भलप र `PeerEndpoint` ठेगाना पठाउँछ र प्राप्त गर्दछ, NAT, पन्चिङ वा डाटा प्लेन प्रकार जान्न आवश्यक छैन; तल्लो तहलाई SSH, रिले वा अनुकूलित ट्रान्सपोर्टमा परिवर्तन गर्दा प्रोटोकल तहको कोड अपरिवर्तित रहन्छ।

सन्देशहरू `kind` को नेमस्पेस अनुसार रुट गरिन्छ, `req_id` ले अनुरोध र प्रतिक्रिया जोड्छ; पेलोडले कुनै पनि [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) प्रकार बोक्न सक्छ।

## प्रयोग र इन्टरफेस

```rust
//! दुई इन-मेमोरी कन्ट्रोल च्यानलले ControlMsg आदानप्रदान गर्ने, र इन्डपोइन्ट तथा पेलोड इन्कोड/डिकोड गर्ने प्रदर्शन।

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

// नो-अप waker: इन-मेमोरी च्यानलको future सधैँ तत्काल तयार हुन्छ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: खाली कार्यान्वयनको vtable ले data सूचकलाई डिरेफरेन्स गर्दैन
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("इन-मेमोरी च्यानल कहिल्यै पेन्डिङ हुँदैन"),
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

  // कुनै पनि mpath-codec प्रकारलाई कन्ट्रोल सन्देश पेलोडमा इन्कोड गर्न सकिन्छ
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

`ControlMsg { kind, req_id, payload }` एकमात्र वायर इन्भलप हो। `[u16 kind | u32 req_id | varint लम्बाइ | payload]` मा इन्कोड गरिन्छ, पेलोडको माथिल्लो सीमा `MAX_MSG_PAYLOAD` (64 KiB) हो, सीमा नाघेमा त्रुटि फर्काइन्छ।

`new(kind, req_id, payload)` ले सन्देश निर्माण गर्छ; `in_namespace(&RangeInclusive<u16>)` ले `kind` तोकिएको नेमस्पेसमा पर्छ कि पर्दैन जाँच्छ।

### नेमस्पेस

| स्थिरांक        | दायरा           | प्रयोग                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | सत्र ह्यान्डशेक र मल्टिपाथ मेटाडाटा वार्ता            |
| `NS_PUNCH`      | 0x0100..=0x01FF | पन्चिङ कन्फिगरेसन आदानप्रदान र सिमल्टेनियस ओपन समन्वय |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | कोन NAT बहु-पोर्ट पन्चिङ                              |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | सिमेट्रिक NAT स्टेप प्रेडिक्सन र पोर्ट स्क्यानिङ      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP सिमल्टेनियस ओपन                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | एप्लिकेसन अनुकूलित विस्तार                            |

### `PeerEndpoint` र `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` वा `Custom(u8)` हुन्छ, जसले कन्ट्रोल च्यानल सुरु गर्ने तल्लो-तह नेटवर्क जनाउँछ। `PeerEndpoint { kind, addr }` ले अपारदर्शी ठेगाना बाइटहरू भण्डारण गर्छ, `new(kind, addr)`, `direct`, `relay`, `ssh` निर्माणका लागि प्रयोग गरिन्छ; ठेगानाको माथिल्लो सीमा `MAX_ENDPOINT_LEN` (1024 बाइट) हो।

### `ControlChannel`

स्थापित भइसकेको कन्ट्रोल च्यानलले चारवटा एसिंक्रोनस विधि मात्र कार्यान्वयन गर्नुपर्छ:

- `remote_endpoint()`: पियर ठेगाना।
- `send(&ControlMsg)`: एउटा सन्देश पठाउँछ।
- `recv()`: अर्को सन्देश प्राप्त गर्छ, च्यानल बन्द हुँदा `Closed` फर्काउँछ।
- `close()`: च्यानल बन्द गर्छ।

फर्काइएको future मा `Send` बाउन्ड हुँदैन, थ्रेड-प्रति-कोर मोडेलले सिधै प्रयोग गर्न सक्छ।

### पेलोड इन्कोड/डिकोड

- `encode_payload_vec(value)`: सिधै हिपमा इन्कोड गर्छ, अस्थायी बफर बचाउँछ।
- `decode_payload::<T>(payload)`: पूरा पेलोड डिकोड गर्छ, पछाडिका बाइटहरू अस्वीकार गर्छ।

### त्रुटिहरू

`Error` ले इन्कोड/डिकोड त्रुटि `Codec`, I/O त्रुटि `Io`, अनुकूलित त्रुटि `Custom`, च्यानल बन्द `Closed`, लम्बाइ सीमा नाघेको `TooLarge`, सन्देश प्रकार नमिलेको `UnexpectedKind { expected, got }` र टाइमआउट `Timeout` समेट्छ।
