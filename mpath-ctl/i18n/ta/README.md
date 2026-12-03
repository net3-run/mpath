# பிரிக்கப்பட்ட கட்டுப்பாட்டுத் தளச் செய்திகள்

கட்டுப்பாட்டுத் தளத் தொடக்கம் மற்றும் சிக்னலிங் சேனல் சுருக்கத்தை வரையறுக்கிறது. மேல் அடுக்கு `ControlMsg` உறைகள் மற்றும் `PeerEndpoint` முகவரிகளை மட்டுமே அனுப்பி பெறுகிறது; NAT, துளையிடல் அல்லது தரவுத் தள வகைகளை அறிய வேண்டியதில்லை; அடிப்படையை SSH, ரிலே அல்லது தனிப்பயன் போக்குவரத்தாக மாற்றினாலும், நெறிமுறை அடுக்குக் குறியீடு மாறாது.

செய்திகள் `kind` சேர்ந்த பெயர்வெளியின் அடிப்படையில் வழிமாற்றப்படுகின்றன, `req_id` கோரிக்கையையும் பதிலையும் இணைக்கிறது; பேலோடு எந்த [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) வகையையும் கொண்டு செல்லலாம்.

## பயன்பாடு மற்றும் இடைமுகம்

```rust
//! நினைவகக் கட்டுப்பாட்டுச் சேனல்கள் இரண்டு `ControlMsg` பரிமாற்றத்தையும், முனைப்புள்ளி மற்றும் பேலோடை குறியாக்க/மறைகுறியாக்கம் செய்வதையும் விளக்குகிறது.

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

// செயல்பாடற்ற வேக்கர்: நினைவகச் சேனலின் future எப்போதும் உடனடியாகத் தயாராக இருக்கும்
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: காலி செயலாக்க vtable, data சுட்டியை dereference செய்யாது
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("நினைவகச் சேனல் தொங்காது"),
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

  // எந்த mpath-codec வகையும் கட்டுப்பாட்டுச் செய்தி பேலோடாக குறியாக்கம் செய்யப்படலாம்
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

`ControlMsg { kind, req_id, payload }` மட்டுமே ஒரே கம்பி உறை. குறியாக்கம் `[u16 kind | u32 req_id | varint நீளம் | payload]`, பேலோடு வரம்பு `MAX_MSG_PAYLOAD` (64 KiB), வரம்பு மீறினால் பிழை திருப்பப்படும்.

`new(kind, req_id, payload)` செய்தியை உருவாக்குகிறது; `in_namespace(&RangeInclusive<u16>)` `kind` குறிப்பிட்ட பெயர்வெளியில் அமைகிறதா எனத் தீர்மானிக்கிறது.

### பெயர்வெளி

| மாறிலி          | வரம்பு          | பயன்பாடு                                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | அமர்வு கைக்குலுக்கல் மற்றும் பல்பாதை மெட்டாடேட்டா பேச்சுவார்த்தை        |
| `NS_PUNCH`      | 0x0100..=0x01FF | துளையிடல் கட்டமைப்பு பரிமாற்றம் மற்றும் ஒரே நேரத் திறப்பு ஒருங்கிணைப்பு |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | கூம்பு NAT பல்போர்ட் துளையிடல்                                          |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | சமச்சீர் NAT படிநிலை முன்கணிப்பு மற்றும் போர்ட் ஸ்கேனிங்                |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP ஒரே நேரத் திறப்பு                                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | பயன்பாட்டு தனிப்பயன் விரிவாக்கம்                                        |

### `PeerEndpoint` மற்றும் `EndpointKind`

`EndpointKind` என்பது `Direct`, `Relay`, `Ssh` அல்லது `Custom(u8)`, இது கட்டுப்பாட்டுச் சேனலைத் தொடங்கும் அடிப்படை நெட்வொர்க்கைக் குறிக்கிறது. `PeerEndpoint { kind, addr }` ஒளிபுகா முகவரி பைட்டுகளைச் சேமிக்கிறது, `new(kind, addr)`, `direct`, `relay`, `ssh` ஆகியவை உருவாக்கப் பயன்படுகின்றன; முகவரி வரம்பு `MAX_ENDPOINT_LEN` (1024 பைட்டுகள்).

### `ControlChannel`

நிறுவப்பட்ட கட்டுப்பாட்டுச் சேனல் நான்கு ஒத்திசைவற்ற முறைகளை மட்டுமே செயல்படுத்த வேண்டும்:

- `remote_endpoint()`: எதிர் முனை முகவரி.
- `send(&ControlMsg)`: ஒரு செய்தியை அனுப்புகிறது.
- `recv()`: அடுத்த செய்தியைப் பெறுகிறது, சேனல் மூடப்பட்டால் `Closed` திருப்பப்படும்.
- `close()`: சேனலை மூடுகிறது.

திருப்பப்படும் future-க்கு `Send` கட்டுப்பாடு இல்லை, ஒவ்வொரு கோருக்கும் ஒரு நூல் மாதிரியில் நேரடியாகப் பயன்படுத்தலாம்.

### பேலோடு குறியாக்க/மறைகுறியாக்கம்

- `encode_payload_vec(value)`: நேரடியாக குவியலில் குறியாக்கம் செய்கிறது, தற்காலிக இடையகத்தைத் தவிர்க்கிறது.
- `decode_payload::<T>(payload)`: முழு பேலோடையும் மறைகுறியாக்கம் செய்கிறது, பின்தொடர் பைட்டுகளை நிராகரிக்கிறது.

### பிழை

`Error` குறியாக்க/மறைகுறியாக்கப் பிழை `Codec`, I/O பிழை `Io`, தனிப்பயன் பிழை `Custom`, சேனல் மூடல் `Closed`, நீள வரம்பு மீறல் `TooLarge`, செய்தி வகை பொருந்தாமை `UnexpectedKind { expected, got }` மற்றும் நேரம் மீறல் `Timeout` ஆகியவற்றை உள்ளடக்குகிறது.
