# Decoupled Control-Plane Messages

Defines the abstraction for control-plane startup and signaling channels. Upper layers only exchange `ControlMsg` envelopes and `PeerEndpoint` addresses without needing to know about NAT, hole-punching, or data-plane types; when the underlying transport is swapped for SSH, relay, or a custom transport, the protocol-layer code remains unchanged.

Messages are routed by the namespace of their `kind`, with `req_id` correlating requests to responses; payloads can carry any [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) type.

## Usage and Interfaces

```rust
//! Demo: two in-memory control channels exchanging ControlMsg, and encoding/decoding endpoints and payloads.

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

// No-op waker: in-memory channel futures are always immediately ready
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: the empty vtable implementation never dereferences the data pointer
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("in-memory channel never suspends"),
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

  // Any mpath-codec type can be encoded as a control message payload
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

`ControlMsg { kind, req_id, payload }` is the sole wire envelope. Encoded as `[u16 kind | u32 req_id | varint length | payload]`, with a payload cap of `MAX_MSG_PAYLOAD` (64 KiB); exceeding the limit returns an error.

`new(kind, req_id, payload)` constructs a message; `in_namespace(&RangeInclusive<u16>)` checks whether `kind` falls within the specified namespace.

### Namespaces

| Constant        | Range           | Purpose                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Session handshake and multipath metadata negotiation             |
| `NS_PUNCH`      | 0x0100..=0x01FF | Hole-punching config exchange and simultaneous-open coordination |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Cone NAT multi-port hole punching                                |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Symmetric NAT step prediction and port scanning                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP simultaneous open                                            |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Application-defined extensions                                   |

### `PeerEndpoint` and `EndpointKind`

`EndpointKind` is `Direct`, `Relay`, `Ssh`, or `Custom(u8)`, representing the underlying network for establishing a control channel. `PeerEndpoint { kind, addr }` holds opaque address bytes; `new(kind, addr)`, `direct`, `relay`, and `ssh` are used for construction. Address cap is `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

An established control channel only needs to implement four async methods:

- `remote_endpoint()`: the peer address.
- `send(&ControlMsg)`: send a message.
- `recv()`: receive the next message; returns `Closed` when the channel is closed.
- `close()`: close the channel.

The returned futures carry no `Send` constraint, so the thread-per-core model can use them directly.

### Payload Encoding/Decoding

- `encode_payload_vec(value)`: encode directly on the heap, avoiding a temporary buffer.
- `decode_payload::<T>(payload)`: decode the full payload; rejects trailing bytes.

### Errors

`Error` covers codec errors `Codec`, I/O errors `Io`, custom errors `Custom`, channel-closed `Closed`, length-exceeded `TooLarge`, unexpected message type `UnexpectedKind { expected, got }`, and timeout `Timeout`.
