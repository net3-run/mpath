# ડીકપલ્ડ કંટ્રોલ પ્લેન સંદેશાઓ

કંટ્રોલ પ્લેન બૂટસ્ટ્રેપિંગ અને સિગ્નલિંગ ચેનલ એબ્સ્ટ્રેક્શન્સ વ્યાખ્યાયિત કરે છે。ઉપરના સ્તરો ફક્ત `ControlMsg` એન્વલપ અને `PeerEndpoint` સરનામાં મોકલે છે અને મેળવે છે; NAT, હોલ પંચિંગ અથવા ડેટા પ્લેનના પ્રકાર વિશે જાણવાની જરૂર નથી。પેટા સ્તરને SSH, રિલે અથવા કસ્ટમ ટ્રાન્સપોર્ટથી બદલવામાં આવે ત્યારે પણ પ્રોટોકોલ સ્તરનો કોડ અપરિવર્તિત રહે છે。

સંદેશાઓને `kind`ના નેમસ્પેસ મુજબ રાઉટ કરવામાં આવે છે અને વિનંતીઓ તથા પ્રતિસાદોને `req_id` વડે સહસંબંધિત કરવામાં આવે છે; પેલોડ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)ના કોઈપણ પ્રકારને ધરાવી શકે છે。

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! બે ઇન-મેમરી કંટ્રોલ ચેનલો ControlMsgની આપલે કરે છે અને એન્ડપોઇન્ટ્સ તથા પેલોડ્સ એન્કોડ/ડિકોડ કરે છે તેનું પ્રદર્શન。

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

// નો-ઓપ waker：ઇન-મેમરી ચેનલના future હંમેશા તાત્કાલિક તૈયાર હોય છે
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ખાલી અમલીકરણવાળું vtable data પોઇન્ટરને ડીરેફરન્સ કરતું નથી
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ઇન-મેમરી ચેનલ પેન્ડિંગ થતી નથી"),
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

  // કોઈપણ mpath-codec પ્રકારને કંટ્રોલ મેસેજ પેલોડ તરીકે એન્કોડ કરી શકાય છે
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

`ControlMsg { kind, req_id, payload }` એ વાયર પરનું એકમાત્ર એન્વલપ છે。તે `[u16 kind | u32 req_id | varint લંબાઈ | payload]` તરીકે એન્કોડ થાય છે; પેલોડની મહત્તમ મર્યાદા `MAX_MSG_PAYLOAD`（64 KiB） છે અને મર્યાદા ઓળંગવા પર ભૂલ પરત આપવામાં આવે છે。

`new(kind, req_id, payload)` સંદેશ બનાવે છે; `in_namespace(&RangeInclusive<u16>)` ચકાસે છે કે `kind` ચોક્કસ નેમસ્પેસમાં આવે છે કે નહીં。

### નેમસ્પેસીસ

| અચળ             | અંતરાલ          | ઉપયોગ                                                      |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | સત્ર હેન્ડશેક અને મલ્ટિપાથ મેટાડેટા વાટાઘાટી               |
| `NS_PUNCH`      | 0x0100..=0x01FF | હોલ પંચિંગ કોન્ફિગરેશનની આપલે અને સિમલ્ટેનિયસ ઓપનનું સંકલન |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | કોન NAT મલ્ટિ-પોર્ટ હોલ પંચિંગ                             |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | સિમેટ્રિક NAT સ્ટેપ પ્રિડિક્શન અને પોર્ટ સ્કેનિંગ          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP સિમલ્ટેનિયસ ઓપન                                        |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | એપ્લિકેશન-વ્યાખ્યાયિત એક્સ્ટેન્શન્સ                        |

### `PeerEndpoint` અને `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` અથવા `Custom(u8)` હોઈ શકે છે અને કંટ્રોલ ચેનલ બૂટસ્ટ્રેપ કરતું પેટા નેટવર્ક દર્શાવે છે。`PeerEndpoint { kind, addr }` અપારદર્શી સરનામાંના બાઇટ્સ સંગ્રહિત કરે છે; `new(kind, addr)`, `direct`, `relay`, `ssh` બનાવટ માટે વપરાય છે。સરનામાંની મહત્તમ મર્યાદા `MAX_ENDPOINT_LEN`（1024 બાઇટ્સ） છે。

### `ControlChannel`

સ્થાપિત કંટ્રોલ ચેનલે ફક્ત ચાર એસિંક્રોનસ મેથડ્સ અમલમાં મૂકવાની જરૂર છે：

- `remote_endpoint()`：સમકક્ષનું સરનામું。
- `send(&ControlMsg)`：એક સંદેશ મોકલે છે。
- `recv()`：આગળનો સંદેશ પ્રાપ્ત કરે છે અને ચેનલ બંધ થાય ત્યારે `Closed` પરત આપે છે。
- `close()`：ચેનલ બંધ કરે છે。

પરત આપવામાં આવેલા future પર `Send` બાઉન્ડ નથી, તેથી થ્રેડ-પર-કોર મોડલમાં તેનો સીધો ઉપયોગ કરી શકાય છે。

### પેલોડ એન્કોડિંગ/ડિકોડિંગ

- `encode_payload_vec(value)`：સીધું હીપ પર એન્કોડ કરે છે અને અસ્થાયી બફરની જરૂર ટાળે છે。
- `decode_payload::<T>(payload)`：સંપૂર્ણ પેલોડ ડિકોડ કરે છે અને ટ્રેલિંગ બાઇટ્સને નકારે છે。

### ભૂલો

`Error` એ એન્કોડિંગ/ડિકોડિંગ ભૂલ `Codec`, I/O ભૂલ `Io`, કસ્ટમ ભૂલ `Custom`, ચેનલ બંધ થવું `Closed`, લંબાઈ મર્યાદા ઓળંગવી `TooLarge`, અણઘડ સંદેશ પ્રકાર `UnexpectedKind { expected, got }` અને ટાઈમઆઉટ `Timeout` આવરી લે છે。
