# విడతగూడిన కంట్రోల్ ప్లేన్ సందేశాలు

కంట్రోల్ ప్లేన్ ప్రారంభం మరియు సిగ్నలింగ్ చానల్ అబ్స్ట్రాక్షన్‌ను నిర్వచిస్తుంది. ఉపరి స్తరం కేవలం `ControlMsg` ఎన్వలప్‌లు మరియు `PeerEndpoint` యాడ్రెస్‌లు మాత్రమే పంపించి అందుకుంటుంది; NAT, హోల్‌పంచ్చింగ్ లేదా డేటా ప్లేన్ రకాలను తెలుసుకోవల్సిన అవసరం లేదు; అల్లర్ స్తరంలో SSH, రిలే లేదా కస్టమ్ ట్రాన్స్‌ఫర్‌ను ఉపయోగించినప్పుడు, ప్రోటోకల్ స్తర కోడ్ మార్చాల్సిన అవసరం లేదు.

సందేశాలు `kind` చెందిన నేమ్‌స్పేస్ ఆధారంగా రౌటింగ్ అవుతాయి, `req_id` ద్వారా అభ్యర్థనలు మరియు ప్రతిస్పందనలు అనుబంధిస్తాయి; పేలౌడ్‌లో ఏదైనా [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) రకాలు నెలకొల్పవచ్చు.

## వినియోగం మరియు ఇంటర్‌ఫేస్

```rust
//! రెండు ఇంటర్న్‌మెమోరీ కంట్రోల్ చానల్‌లు ControlMsg మార్పిడి చేయడం, మరియు ఎండ్‌పాయింట్లు, పేలౌడ్‌లను ఎంకోడ్/డికోడ్ చేయడం యొక్క ప్రదర్శన.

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

// నో-ఆపరేషన్ waker: ఇంటర్న్‌మెమోరీ చానల్‌లోని future ఎప్పుడూ తక్షణమే రెడీ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ఖాళీ అమలు వైట్బుల్ data పాయింటర్‌ను డీరెఫరెన్స్ చేయదు
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ఇంటర్న్‌మెమోరీ చానల్ నిలిచిపోదు"),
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

  // ఏ mpath-codec రకమైనా కంట్రోల్ సందేశ పేలౌడ్‌గా ఎంకోడ్ చేయవచ్చు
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

`ControlMsg { kind, req_id, payload }` ఒంటే ఒకటి వైర్-ఆన్ ఎన్వలప్. ఎంకోడింగ్ `[u16 kind | u32 req_id | varint లెంగ్త్ | payload]`, పేలౌడ్ హామీ `MAX_MSG_PAYLOAD` (64 KiB), అధిగమించితే తప్పు వాపస్‌లో చూపిస్తుంది.

`new(kind, req_id, payload)` సందేశం సృష్టిస్తుంది; `in_namespace(&RangeInclusive<u16>)` `kind` అందిన నేమ్‌స్పేస్‌లో ఉందో లేదో తనిఖీ చేస్తుంది.

### నేమ్‌స్పేస్‌లు

| స్థిరాంకం       | యవ్వళం          | వాడకూం                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | సెషన్ హ్యాండ్‌షేక్ మరియు మల్టీ‌పాస్‌ మెటాడేటా టర్మినేషన్      |
| `NS_PUNCH`      | 0x0100..=0x01FF | హోల్‌పంచ్చింగ్ కాంఫిగరేషన్ మార్పిడి మరియు సమకాలీన ఓపెన్ కారణం |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | కోన్‌షన్ NAT మల్టీ‌పర్ట్ హోల్‌పంచ్చింగ్                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | సిమెట్రీక్ NAT స్టెప్ ఫోరెకాస్ట్ మరియు పోర్ట్ స్కాన్          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP సమకాలీన ఓపెన్                                             |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | యాప్లికేషన్ కస్టమ్ ఎక్స్‌పాన్షన్                              |

### `PeerEndpoint` మరియు `EndpointKind`

`EndpointKind` అనేది `Direct`, `Relay`, `Ssh` లేదా `Custom(u8)`, కంట్రోల్ చానల్ ప్రారంభించే అల్లర్ నెట్‌వర్క్‌ను సూచిస్తుంది. `PeerEndpoint { kind, addr }` ఓపాక్ యాడ్రెస్ బైట్స్‌ను నిల్వ చేస్తుంది, `new(kind, addr)`, `direct`, `relay`, `ssh` సృష్టికొరకు; యాడ్రెస్ హామీ `MAX_ENDPOINT_LEN` (1024 బైట్లు).

### `ControlChannel`

ఏర్పాడబడిన కంట్రోల్ చానల్ కేవలం నాలుగు అసింక్రోనస్ మెథడ్స్‌ను అమలు చేయాలి:

- `remote_endpoint()`: పరస్పర యాడ్రెస్.
- `send(&ControlMsg)`: ఒక సందేశం పంపడం.
- `recv()`: తదుపరి సందేశం అందుకోవడం, చానల్ మూయగా `Closed` వాపస్‌లో చూపిస్తుంది.
- `close()`: చానల్ మూసివేయడం.

వాపస్‌లోని future లకు `Send` పరిమితి లేదు, త్రెడ్-పర్-కొర్ మోడల్ నేరుగా ఉపయోగించవచ్చు.

### పేలౌడ్ ఎంకోడింగ్/డికోడింగ్

- `encode_payload_vec(value)`: నేరుగా హెప్‌లో ఎంకోడ్ చేస్తుంది, తాత్కాలిక బఫర్ అవసరాన్ని తొలగిస్తుంది.
- `decode_payload::<T>(payload)`: పూర్తి పేలౌడ్‌ను డికోడ్ చేస్తుంది, తర్వాతి బైట్‌లను ఖండన చేస్తుంది.

### తప్పులు

`Error` ఎంకోడింగ్/డికోడింగ్ తప్పులు `Codec`, I/O తప్పులు `Io`, కస్టమ్ తప్పులు `Custom`, చానల్ మూసివేయడం `Closed`, లెంగ్త్ అధిగమనం `TooLarge`, సందేశ రకం అనుకూలత లేదు `UnexpectedKind { expected, got }`, టైమ్‌అవుట్ `Timeout` కవర్ చేస్తుంది.
