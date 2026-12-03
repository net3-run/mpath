# ಬೇರ್ಪಡಿಸಲಾದ ನಿಯಂತ್ರಣ ಪ್ಲೇನ್ ಸಂದೇಶಗಳು

ನಿಯಂತ್ರಣ ಪ್ಲೇನ್ ಪ್ರಾರಂಭ ಮತ್ತು ಸಿಗ್ನಲಿಂಗ್ ಚಾನೆಲ್ ಅಬ್ಸ್ಟ್ರಾಕ್ಷನ್ ಅನ್ನು ವ್ಯಾಖ್ಯಾನಿಸುತ್ತದೆ. ಮೇಲಿನ ಪದರವು ಕೇವಲ `ControlMsg` ಎನ್ವಲಪ್ ಮತ್ತು `PeerEndpoint` ವಿಳಾಸಗಳನ್ನು ಕಳುಹಿಸುತ್ತದೆ ಮತ್ತು ಸ್ವೀಕರಿಸುತ್ತದೆ, NAT, ಹೋಲ್ ಪಂಚಿಂಗ್ ಅಥವಾ ಡೇಟಾ ಪ್ಲೇನ್ ಪ್ರಕಾರಗಳನ್ನು ತಿಳಿಯಬೇಕಾಗಿಲ್ಲ; ಅಂಡರ್ಲೈಯಿಂಗ್ ಅನ್ನು SSH, ರಿಲೇ ಅಥವಾ ಕಸ್ಟಮ್ ಟ್ರಾನ್ಸ್‌ಪೋರ್ಟ್‌ಗೆ ಬದಲಿಸಿದಾಗ ಪ್ರೋಟೋಕಾಲ್ ಪದರದ ಕೋಡ್ ಬದಲಾಗುವುದಿಲ್ಲ.

ಸಂದೇಶಗಳನ್ನು `kind` ಸೇರಿರುವ ನೇಮ್‌ಸ್ಪೇಸ್ ಪ್ರಕಾರ ರೂಟ್ ಮಾಡಲಾಗುತ್ತದೆ, `req_id` ಬಳಸಿ ವಿನಂತಿ ಮತ್ತು ಪ್ರತಿಕ್ರಿಯೆಯನ್ನು ಸಂಯೋಜಿಸಲಾಗುತ್ತದೆ; ಪೇಲೋಡ್ ಯಾವುದೇ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ಪ್ರಕಾರವನ್ನು ಹೊತ್ತೊಯ್ಯಬಹುದು.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್ಫೇಸ್

```rust
//! ಎರಡು ಇನ್-ಮೆಮೊರಿ ನಿಯಂತ್ರಣ ಚಾನೆಲ್‌ಗಳು ControlMsg ಅನ್ನು ವಿನಿಮಯ ಮಾಡುವುದನ್ನು ಮತ್ತು ಎಂಡ್‌ಪಾಯಿಂಟ್ ಹಾಗೂ ಪೇಲೋಡ್ ಅನ್ನು ಎನ್‌ಕೋಡ್/ಡೀಕೋಡ್ ಮಾಡುವುದನ್ನು ಪ್ರದರ್ಶಿಸುತ್ತದೆ.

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

// ನೋ-ಆಪ್ ವೇಕರ್：ಇನ್-ಮೆಮೊರಿ ಚಾನೆಲ್‌ನ ಫ್ಯೂಚರ್ ಯಾವಾಗಲೂ ತಕ್ಷಣ ಸಿದ್ಧವಾಗಿರುತ್ತದೆ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ಖಾಲಿ ಅನುಷ್ಠಾನದ vtable data ಪಾಯಿಂಟರ್ ಅನ್ನು ಡೀರೆಫರೆನ್ಸ್ ಮಾಡುವುದಿಲ್ಲ
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ಇನ್-ಮೆಮೊರಿ ಚಾನೆಲ್ ನಿಲಂಬಿತವಾಗುವುದಿಲ್ಲ"),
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

  // ಯಾವುದೇ mpath-codec ಪ್ರಕಾರವನ್ನು ನಿಯಂತ್ರಣ ಸಂದೇಶದ ಪೇಲೋಡ್ ಆಗಿ ಎನ್‌ಕೋಡ್ ಮಾಡಬಹುದು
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

`ControlMsg { kind, req_id, payload }` ಒಂದೇ ಆನ್-ವೈರ್ ಎನ್ವಲಪ್ ಆಗಿದೆ. `[u16 kind | u32 req_id | varint ಉದ್ದ | payload]` ಆಗಿ ಎನ್‌ಕೋಡ್ ಮಾಡಲಾಗುತ್ತದೆ, ಪೇಲೋಡ್ ಮಿತಿ `MAX_MSG_PAYLOAD`（64 KiB）, ಮಿತಿ ಮೀರಿದರೆ ದೋಷವನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.

`new(kind, req_id, payload)` ಸಂದೇಶವನ್ನು ನಿರ್ಮಿಸುತ್ತದೆ; `in_namespace(&RangeInclusive<u16>)` `kind` ನಿರ್ದಿಷ್ಟ ನೇಮ್‌ಸ್ಪೇಸ್‌ನಲ್ಲಿದೆಯೇ ಎಂದು ನಿರ್ಧರಿಸುತ್ತದೆ.

### ನೇಮ್‌ಸ್ಪೇಸ್

| ಸ್ಥಿರಾಂಕ        | ಶ್ರೇಣಿ          | ಉದ್ದೇಶ                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | ಸೆಷನ್ ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಮತ್ತು ಬಹು-ಮಾರ್ಗ ಮೆಟಾಡೇಟಾ ಮಾತುಕತೆ        |
| `NS_PUNCH`      | 0x0100..=0x01FF | ಹೋಲ್ ಪಂಚಿಂಗ್ ಕಾನ್ಫಿಗರೇಶನ್ ವಿನಿಮಯ ಮತ್ತು ಏಕಕಾಲಿಕ ಓಪನ್ ಸಮನ್ವಯ |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | ಕೋನ್ NAT ಬಹು-ಪೋರ್ಟ್ ಹೋಲ್ ಪಂಚಿಂಗ್                           |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | ಸಿಮೆಟ್ರಿಕ್ NAT ಸ್ಟೆಪ್ ಮುನ್ಸೂಚನೆ ಮತ್ತು ಪೋರ್ಟ್ ಸ್ಕ್ಯಾನಿಂಗ್   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP ಏಕಕಾಲಿಕ ಓಪನ್                                           |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ಅಪ್ಲಿಕೇಶನ್ ಕಸ್ಟಮ್ ವಿಸ್ತರಣೆಗಳು                              |

### `PeerEndpoint` ಮತ್ತು `EndpointKind`

`EndpointKind` ಯು `Direct`, `Relay`, `Ssh` ಅಥವಾ `Custom(u8)`, ಇದು ನಿಯಂತ್ರಣ ಚಾನೆಲ್ ಪ್ರಾರಂಭಿಸುವ ಅಂಡರ್ಲೈಯಿಂಗ್ ನೆಟ್‌ವರ್ಕ್ ಅನ್ನು ಸೂಚಿಸುತ್ತದೆ. `PeerEndpoint { kind, addr }` ಅಪಾರದರ್ಶಕ ವಿಳಾಸ ಬೈಟ್‌ಗಳನ್ನು ಸಂಗ್ರಹಿಸುತ್ತದೆ; ನಿರ್ಮಾಣಕ್ಕಾಗಿ `new(kind, addr)`, `direct`, `relay`, `ssh` ಬಳಸಲಾಗುತ್ತದೆ; ವಿಳಾಸ ಮಿತಿ `MAX_ENDPOINT_LEN`（1024 ಬೈಟ್‌ಗಳು）.

### `ControlChannel`

ಸ್ಥಾಪಿತ ನಿಯಂತ್ರಣ ಚಾನೆಲ್ ಕೇವಲ ನಾಲ್ಕು ಅಸಿಂಕ್ರೋನಸ್ ವಿಧಾನಗಳನ್ನು ಅನುಷ್ಠಾನಗೊಳಿಸಬೇಕು：

- `remote_endpoint()`：ಪೀರ್ ವಿಳಾಸ。
- `send(&ControlMsg)`：ಒಂದು ಸಂದೇಶವನ್ನು ಕಳುಹಿಸುತ್ತದೆ。
- `recv()`：ಮುಂದಿನ ಸಂದೇಶವನ್ನು ಸ್ವೀಕರಿಸುತ್ತದೆ, ಚಾನೆಲ್ ಮುಚ್ಚಿದಾಗ `Closed` ಅನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ。
- `close()`：ಚಾನೆಲ್ ಅನ್ನು ಮುಚ್ಚುತ್ತದೆ。

ಹಿಂತಿರುಗಿಸಿದ ಫ್ಯೂಚರ್‌ಗೆ `Send` ನಿರ್ಬಂಧವಿಲ್ಲ; ಥ್ರೆಡ್-ಪರ್-ಕೋರ್ ಮಾದರಿಯಲ್ಲಿ ನೇರವಾಗಿ ಬಳಸಬಹುದು。

### ಪೇಲೋಡ್ ಎನ್‌ಕೋಡಿಂಗ್/ಡೀಕೋಡಿಂಗ್

- `encode_payload_vec(value)`：ನೇರವಾಗಿ ಹೀಪ್‌ನಲ್ಲಿ ಎನ್‌ಕೋಡ್ ಮಾಡುತ್ತದೆ, ತಾತ್ಕಾಲಿಕ ಬಫರ್ ಅನ್ನು ತಪ್ಪಿಸುತ್ತದೆ。
- `decode_payload::<T>(payload)`：ಸಂಪೂರ್ಣ ಪೇಲೋಡ್ ಅನ್ನು ಡೀಕೋಡ್ ಮಾಡುತ್ತದೆ, ಹಿಂಬಾಲಿಸುವ ಬೈಟ್‌ಗಳನ್ನು ನಿರಾಕರಿಸುತ್ತದೆ。

### ದೋಷಗಳು

`Error` ಯು ಕೋಡೆಕ್ ದೋಷ `Codec`, I/O ದೋಷ `Io`, ಕಸ್ಟಮ್ ದೋಷ `Custom`, ಚಾನೆಲ್ ಮುಚ್ಚುವಿಕೆ `Closed`, ಉದ್ದ ಮಿತಿ ಮೀರಿಕೆ `TooLarge`, ಸಂದೇಶ ಪ್ರಕಾರ ಹೊಂದಿಕೆಯಾಗದಿರುವಿಕೆ `UnexpectedKind { expected, got }` ಮತ್ತು ಟೈಮೌಟ್ `Timeout` ಅನ್ನು ಒಳಗೊಳ್ಳುತ್ತದೆ。
