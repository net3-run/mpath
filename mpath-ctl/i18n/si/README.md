# විසන්ධි කළ පාලන තල පණිවිඩ

පාලන තල ආරම්භ කිරීම සහ සංඥා නාලිකා සඳහා වියුක්තකරණය අර්ථ දක්වයි. ඉහළ ස්ථරයට අවශ්‍ය වන්නේ `ControlMsg` ලියුම් කවර සහ `PeerEndpoint` ලිපින යැවීම/ලබා ගැනීම පමණි; NAT, සිදුරු කිරීම හෝ දත්ත තල වර්ග දැන ගැනීම අවශ්‍ය නැත; යටි තට්ටුව SSH, රිලේ හෝ අභිරුචි සම්ප්‍රේෂණයක් ලෙස මාරු කළ විට ප්‍රොටොකොල් ස්ථර කේතය වෙනස් නොවේ.

පණිවිඩ `kind` අයත් වන නාම අවකාශය අනුව මාර්ගගත වේ; `req_id` මගින් ඉල්ලීම සහ ප්‍රතිචාරය සම්බන්ධ කරයි; පේලෝඩ්ට ඕනෑම [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) වර්ගයක් රැගෙන යා හැක.

## භාවිතය සහ අතුරුමුහුණත

```rust
//! මතක පාලන නාලිකා දෙකක් `ControlMsg` හුවමාරු කරන ආකාරය සහ අන්ත ලක්ෂ්‍ය සහ පේලෝඩ් කේතන/විකේතනය කරන ආකාරය නිරූපණය කරයි.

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

// ක්‍රියාවක් නොකරන waker: මතක නාලිකාවේ future සැමවිටම වහාම සූදානම්
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: හිස් ක්‍රියාත්මක කිරීමේ vtable data දර්ශකය dereference නොකරයි
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("මතක නාලිකාව කිසිදාක අත්හිටුවන්නේ නැත"),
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

  // ඕනෑම mpath-codec වර්ගයක් පාලන පණිවිඩ පේලෝඩ් ලෙස කේතනය කළ හැක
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

`ControlMsg { kind, req_id, payload }` යනු එකම වයර් ලියුම් කවරය වේ. කේතනය වන්නේ `[u16 kind | u32 req_id | varint දිග | payload]` ලෙසය; පේලෝඩ් උපරිමය `MAX_MSG_PAYLOAD` (64 KiB), සීමාව ඉක්මවූ විට දෝෂයක් ආපසු දෙයි.

`new(kind, req_id, payload)` පණිවිඩයක් ගොඩනඟයි; `in_namespace(&RangeInclusive<u16>)` මගින් `kind` නිශ්චිත නාම අවකාශයට අයත්ද යන්න තීරණය කරයි.

### නාම අවකාශ

| නියත            | පරාසය           | භාවිතය                                                           |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | සැසි handshake සහ බහු මාර්ගක මෙටාදත්ත සාකච්ඡාව                   |
| `NS_PUNCH`      | 0x0100..=0x01FF | සිදුරු කිරීමේ වින්‍යාස හුවමාරුව සහ එකවර විවෘත කිරීම සම්බන්ධීකරණය |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | කෝන් NAT බහු-පෝට් සිදුරු කිරීම                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | සමමිතික NAT පියවර පුරෝකථනය සහ පෝට් ස්කෑන්                        |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP එකවර විවෘත කිරීම                                             |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | යෙදුම් අභිරුචි දිගුව                                             |

### `PeerEndpoint` සහ `EndpointKind`

`EndpointKind` යනු `Direct`, `Relay`, `Ssh` හෝ `Custom(u8)` වන අතර, පාලන නාලිකාව ආරම්භ කරන යටි ජාලය නියෝජනය කරයි. `PeerEndpoint { kind, addr }` විනිවිද නොපෙනෙන ලිපින බයිට රඳවා ගනී; `new(kind, addr)`, `direct`, `relay`, `ssh` ගොඩනැගීමට භාවිත වේ; ලිපින උපරිමය `MAX_ENDPOINT_LEN` (බයිට 1024).

### `ControlChannel`

ස්ථාපිත පාලන නාලිකාවක් සඳහා අසමමුහුර්ත ක්‍රම හතරක් පමණක් ක්‍රියාත්මක කළ යුතුය:

- `remote_endpoint()`: පීර් අන්ත ලිපිනය.
- `send(&ControlMsg)`: පණිවිඩයක් යවයි.
- `recv()`: ඊළඟ පණිවිඩය ලබා ගනියි; නාලිකාව වැසුණු විට `Closed` ආපසු දෙයි.
- `close()`: නාලිකාව වසයි.

ආපසු දෙන future සඳහා `Send` සීමාවක් නොමැති අතර, thread-per-core ආකෘතියේ සෘජුවම භාවිත කළ හැක.

### පේලෝඩ් කේතනය සහ විකේතනය

- `encode_payload_vec(value)`: heap මත සෘජුවම කේතනය කරයි, තාවකාලික බෆරයක් අවශ්‍ය නොවේ.
- `decode_payload::<T>(payload)`: සම්පූර්ණ පේලෝඩ් විකේතනය කරයි, පසුපස ඇති බයිට ප්‍රතික්ෂේප කරයි.

### දෝෂ

`Error` ආවරණය කරන්නේ කේතන/විකේතන දෝෂ `Codec`, I/O දෝෂ `Io`, අභිරුචි දෝෂ `Custom`, නාලිකාව වැසීම `Closed`, දිග සීමාව ඉක්මවීම `TooLarge`, පණිවිඩ වර්ගය නොගැළපීම `UnexpectedKind { expected, got }` සහ කාලය ඉක්මවීම `Timeout` යන්නයි.
