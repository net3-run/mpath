# ਡੀਕਪਲਡ ਕੰਟਰੋਲ ਪਲੇਨ ਸੁਨੇਹੇ

ਕੰਟਰੋਲ ਪਲੇਨ ਸਟਾਰਟਅਪ ਅਤੇ ਸਿਗਨਲਿੰਗ ਚੈਨਲ ਐਬਸਟਰੈਕਸ਼ਨ ਪਰਿਭਾਸ਼ਿਤ ਕਰਦਾ ਹੈ। ਉੱਪਰੀ ਪਰਤ ਕੇਵਲ `ControlMsg` ਐਨਵਲਪ ਅਤੇ `PeerEndpoint` ਪਤੇ ਭੇਜਦੀ ਅਤੇ ਪ੍ਰਾਪਤ ਕਰਦੀ ਹੈ, NAT, ਹੋਲ ਪੰਚਿੰਗ ਜਾਂ ਡੇਟਾ ਪਲੇਨ ਕਿਸਮਾਂ ਨੂੰ ਸਮਝਣ ਦੀ ਲੋੜ ਨਹੀਂ; ਅੰਡਰਲਾਈੰਗ ਨੂੰ SSH, ਰੀਲੇ ਜਾਂ ਕਸਟਮ ਟ੍ਰਾਂਸਪੋਰਟ ਵਿੱਚ ਬਦਲਣ 'ਤੇ ਪ੍ਰੋਟੋਕੋਲ ਪਰਤ ਦਾ ਕੋਡ ਨਹੀਂ ਬਦਲਦਾ।

ਸੁਨੇਹੇ `kind` ਦੇ ਨਾਮਸਪੇਸ ਅਨੁਸਾਰ ਰੂਟ ਹੁੰਦੇ ਹਨ, ਅਤੇ `req_id` ਨਾਲ ਬੇਨਤੀ ਅਤੇ ਜਵਾਬ ਨੂੰ ਜੋੜਿਆ ਜਾਂਦਾ ਹੈ; ਪੇਲੋਡ ਕੋਈ ਵੀ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ਕਿਸਮ ਲੈ ਸਕਦਾ ਹੈ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! ਦੋ ਇਨ-ਮੈਮੋਰੀ ਕੰਟਰੋਲ ਚੈਨਲਾਂ ਵਿਚਕਾਰ ControlMsg ਦਾ ਆਦਾਨ-ਪ੍ਰਦਾਨ ਦਰਸਾਉਂਦਾ ਹੈ, ਅਤੇ ਐਂਡਪੌਇੰਟ ਅਤੇ ਪੇਲੋਡ ਨੂੰ ਐਨਕੋਡ/ਡੀਕੋਡ ਕਰਦਾ ਹੈ।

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

// ਨੋ-ਓਪ waker: ਇਨ-ਮੈਮੋਰੀ ਚੈਨਲ ਦਾ future ਹਮੇਸ਼ਾਂ ਤੁਰੰਤ ਤਿਆਰ ਹੁੰਦਾ ਹੈ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ਖਾਲੀ ਇੰਪਲੀਮੈਂਟੇਸ਼ਨ ਦਾ vtable data ਪੁਆਇੰਟਰ ਨੂੰ ਡੀਰੈਫਰੈਂਸ ਨਹੀਂ ਕਰਦਾ
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ਇਨ-ਮੈਮੋਰੀ ਚੈਨਲ ਕਦੇ ਵੀ ਲਟਕਦਾ ਨਹੀਂ"),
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

  // ਕੋਈ ਵੀ mpath-codec ਕਿਸਮ ਕੰਟਰੋਲ ਸੁਨੇਹੇ ਦੇ ਪੇਲੋਡ ਵਜੋਂ ਐਨਕੋਡ ਕੀਤੀ ਜਾ ਸਕਦੀ ਹੈ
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

`ControlMsg { kind, req_id, payload }` ਇੱਕੋ-ਇਕ ਵਾਇਰ ਐਨਵਲਪ ਹੈ। ਇਸਦਾ ਐਨਕੋਡਿੰਗ `[u16 kind | u32 req_id | varint ਲੰਬਾਈ | payload]` ਹੈ, ਪੇਲੋਡ ਦੀ ਅਧਿਕਤਮ ਸੀਮਾ `MAX_MSG_PAYLOAD` (64 KiB) ਹੈ, ਅਤੇ ਸੀਮਾ ਤੋਂ ਵੱਧ ਹੋਣ 'ਤੇ ਗਲਤੀ ਵਾਪਸ ਕਰਦਾ ਹੈ।

`new(kind, req_id, payload)` ਸੁਨੇਹਾ ਬਣਾਉਂਦਾ ਹੈ; `in_namespace(&RangeInclusive<u16>)` ਇਹ ਨਿਰਧਾਰਿਤ ਕਰਦਾ ਹੈ ਕਿ `kind` ਨਿਰਦਿਸ਼ਟ ਨਾਮਸਪੇਸ ਵਿੱਚ ਆਉਂਦਾ ਹੈ ਜਾਂ ਨਹੀਂ।

### ਨਾਮਸਪੇਸ

| ਸਥਿਰਾਂਕ         | ਰੇਂਜ            | ਵਰਤੋਂ                                                         |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | ਸੈਸ਼ਨ ਹੈਂਡਸ਼ੇਕ ਅਤੇ ਮਲਟੀਪਾਥ ਮੈਟਾਡੇਟਾ ਨੈਗੋਸ਼ੀਏਸ਼ਨ               |
| `NS_PUNCH`      | 0x0100..=0x01FF | ਹੋਲ ਪੰਚਿੰਗ ਕਨਫਿਗਰੇਸ਼ਨ ਅਦਲਾ-ਬਦਲੀ ਅਤੇ ਸਮਕਾਲੀ ਓਪਨਿੰਗ ਕੋਆਰਡੀਨੇਸ਼ਨ |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | ਕੋਨ NAT ਮਲਟੀ-ਪੋਰਟ ਹੋਲ ਪੰਚਿੰਗ                                  |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | ਸਿਮੈਟ੍ਰਿਕ NAT ਸਟੈਪ ਪ੍ਰਿਡਿਕਸ਼ਨ ਅਤੇ ਪੋਰਟ ਸਕੈਨਿੰਗ                |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP ਸਮਕਾਲੀ ਓਪਨਿੰਗ                                             |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ਐਪਲੀਕੇਸ਼ਨ ਕਸਟਮ ਐਕਸਟੈਂਸ਼ਨ                                      |

### `PeerEndpoint` ਅਤੇ `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` ਜਾਂ `Custom(u8)` ਹੈ, ਜੋ ਕੰਟਰੋਲ ਚੈਨਲ ਸ਼ੁਰੂ ਕਰਨ ਵਾਲੇ ਅੰਡਰਲਾਈੰਗ ਨੈੱਟਵਰਕ ਨੂੰ ਦਰਸਾਉਂਦਾ ਹੈ। `PeerEndpoint { kind, addr }` ਅਪਾਰਦਰਸ਼ੀ ਪਤਾ ਬਾਈਟਾਂ ਸੰਭਾਲਦਾ ਹੈ, `new(kind, addr)`, `direct`, `relay`, `ssh` ਨਿਰਮਾਣ ਲਈ ਵਰਤੇ ਜਾਂਦੇ ਹਨ; ਪਤੇ ਦੀ ਅਧਿਕਤਮ ਸੀਮਾ `MAX_ENDPOINT_LEN` (1024 ਬਾਈਟ) ਹੈ।

### `ControlChannel`

ਸਥਾਪਿਤ ਕੰਟਰੋਲ ਚੈਨਲ ਨੂੰ ਕੇਵਲ ਚਾਰ ਅਸਿੰਕ੍ਰੋਨਸ ਵਿਧੀਆਂ ਲਾਗੂ ਕਰਨੀਆਂ ਲੋੜੀਂਦੀਆਂ ਹਨ:

- `remote_endpoint()`: ਪੀਅਰ ਪਤਾ।
- `send(&ControlMsg)`: ਇੱਕ ਸੁਨੇਹਾ ਭੇਜਦਾ ਹੈ।
- `recv()`: ਅਗਲਾ ਸੁਨੇਹਾ ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ, ਚੈਨਲ ਬੰਦ ਹੋਣ 'ਤੇ `Closed` ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `close()`: ਚੈਨਲ ਬੰਦ ਕਰਦਾ ਹੈ।

ਵਾਪਸ ਕੀਤਾ ਗਿਆ future `Send` ਬਾਊਂਡ ਤੋਂ ਬਿਨਾਂ ਹੁੰਦਾ ਹੈ, ਥ੍ਰੈਡ-ਪ੍ਰਤੀ-ਕੋਰ ਮਾਡਲ ਵਿੱਚ ਸਿੱਧਾ ਵਰਤਿਆ ਜਾ ਸਕਦਾ ਹੈ।

### ਪੇਲੋਡ ਐਨਕੋਡਿੰਗ/ਡੀਕੋਡਿੰਗ

- `encode_payload_vec(value)`: ਸਿੱਧਾ ਹੀਪ 'ਤੇ ਐਨਕੋਡ ਕਰਦਾ ਹੈ, ਅਸਥਾਈ ਬਫਰ ਤੋਂ ਬਚਦਾ ਹੈ।
- `decode_payload::<T>(payload)`: ਪੂਰਾ ਪੇਲੋਡ ਡੀਕੋਡ ਕਰਦਾ ਹੈ, ਟ੍ਰੇਲਿੰਗ ਬਾਈਟਾਂ ਨੂੰ ਅਸਵੀਕਾਰ ਕਰਦਾ ਹੈ।

### ਗਲਤੀਆਂ

`Error` ਕੋਡੈਕ ਗਲਤੀ `Codec`, I/O ਗਲਤੀ `Io`, ਕਸਟਮ ਗਲਤੀ `Custom`, ਚੈਨਲ ਬੰਦ `Closed`, ਲੰਬਾਈ ਸੀਮਾ ਤੋਂ ਵੱਧ `TooLarge`, ਸੁਨੇਹਾ ਕਿਸਮ ਬੇਮੇਲ `UnexpectedKind { expected, got }` ਅਤੇ ਟਾਈਮਆਊਟ `Timeout` ਨੂੰ ਕਵਰ ਕਰਦਾ ਹੈ।
