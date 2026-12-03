# Mga decoupled na mensahe ng control plane

Tumutukoy ito sa abstraction para sa pagsisimula ng control plane at signaling channel. Ang upper layer ay nagpapadala at tumatanggap lamang ng `ControlMsg` envelope at `PeerEndpoint` address, at hindi kailangang malaman ang NAT, hole punching, o uri ng data plane; kapag pinalitan ang underlying layer ng SSH, relay, o custom na transport, hindi nagbabago ang code ng protocol layer.

Ang mga mensahe ay niruruta ayon sa namespace na kinabibilangan ng `kind`, at ang `req_id` ang nag-uugnay ng request at response; ang payload ay maaaring magdala ng anumang uri ng [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Paggamit at interface

```rust
//! Nagpapakita ng dalawang in-memory control channel na nagpapalitan ng ControlMsg, at nag-e-encode/decode ng endpoint at payload.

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

// Waker na walang operasyon: laging agad na ready ang future ng in-memory channel
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: Hindi nagde-dereference sa data pointer ang vtable ng walang-lamang implementasyon
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Hindi magiging pending ang in-memory channel"),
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

  // Maaaring i-encode ang anumang uri ng mpath-codec bilang payload ng control message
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

Ang `ControlMsg { kind, req_id, payload }` ang tanging on-wire envelope. Naka-encode ito bilang `[u16 kind | u32 req_id | varint haba | payload]`, ang limit ng payload ay `MAX_MSG_PAYLOAD` (64 KiB), at nagbabalik ng error kapag lumampas.

Gumagawa ng mensahe ang `new(kind, req_id, payload)`; sinusuri ng `in_namespace(&RangeInclusive<u16>)` kung nasa tinukoy na namespace ang `kind`.

### Mga Namespace

| Constant        | Saklaw          | Gamit                                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Session handshake at negosasyon ng multipath metadata                     |
| `NS_PUNCH`      | 0x0100..=0x01FF | Pagpapalitan ng hole punching config at koordinasyon ng simultaneous open |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Multi-port na hole punching para sa cone NAT                              |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Step prediction at port scanning para sa symmetric NAT                    |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP simultaneous open                                                     |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Mga custom na extension ng application                                    |

### `PeerEndpoint` at `EndpointKind`

Ang `EndpointKind` ay `Direct`, `Relay`, `Ssh`, o `Custom(u8)`, na kumakatawan sa underlying network ng control channel na sinisimulan. Ang `PeerEndpoint { kind, addr }` ay nag-iimbak ng opaque na address bytes; ang `new(kind, addr)`, `direct`, `relay`, `ssh` ay ginagamit sa pagbuo; ang limit ng address ay `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

Ang naitatag nang control channel ay kailangan lamang mag-implement ng apat na async na method:

- `remote_endpoint()`: Address ng peer.
- `send(&ControlMsg)`: Nagpapadala ng isang mensahe.
- `recv()`: Tumanggap ng susunod na mensahe; nagbabalik ng `Closed` kapag sarado ang channel.
- `close()`: Isinasara ang channel.

Ang ibinabalik na future ay walang `Send` bound, at direktang magagamit sa thread-per-core model.

### Pag-encode at pag-decode ng payload

- `encode_payload_vec(value)`: Direktang nag-e-encode sa heap, na inaalis ang pansamantalang buffer.
- `decode_payload::<T>(payload)`: Nagde-decode ng buong payload, tinatanggihan ang trailing bytes.

### Mga Error

Sinasaklaw ng `Error` ang encode/decode error na `Codec`, I/O error na `Io`, custom error na `Custom`, pagsasara ng channel na `Closed`, paglampas sa haba na `TooLarge`, hindi tugmang uri ng mensahe na `UnexpectedKind { expected, got }`, at timeout na `Timeout`.
