# Malakoplita kontrolplana mesaĝaro

Definas abstraktojn de la lanĉo de la kontrolplano kaj de la signalizaj kanaloj. La supra tavolo nur sendas kaj ricevas la koverĉon `ControlMsg` kaj la adreson `PeerEndpoint`, sen bezoni scii pri NAT, traborado aŭ la tipoj de la datumplano; kiam la suba tavolo estas anstataŭigata per SSH, retransiro aŭ propriga transporto, la protokoltava kodo ne ŝanĝiĝas.

Mesaĝoj estas itinertarĝataj laŭ la nomspaco al kiu apartenas `kind`; `req_id` ligas petojn kaj respondojn; la ŝarĝo povas transporti ajnan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tipon.

## Uzado kaj interfacoj

```rust
//! Demontras interŝanĝon de ControlMsg inter du memoraj kontrolaj kanaloj, kaj kodon/dekodon de finpunktoj kaj ŝarĝoj.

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

// Senaga waker: la futuro de la memora kanalo ĉiam estas tuj preta
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SEKURECO: La vtable de la nula realigo ne referencas la data-indikon
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("La memora kanalo ne suspendos"),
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

  // Iu ajn mpath-codec tipo povas esti kodita kiel ŝarĝo de kontrolmesaĝo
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

`ControlMsg { kind, req_id, payload }` estas la sola reta koverĉo. Kodigxata kiel `[u16 kind | u32 req_id | varint longo | payload]`, la supro de la ŝarĝo estas `MAX_MSG_PAYLOAD` (64 KiB); superlimo rezultas eraron.

`new(kind, req_id, payload)` konstruas mesaĝon; `in_namespace(&RangeInclusive<u16>)` kontrolas ĉu `kind` falas en la specitan nomspacon.

### Nomspacoj

| Konstanto       | Intervo         | Uzo                                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sesia saluto kaj multipata metadatumintertraktado                       |
| `NS_PUNCH`      | 0x0100..=0x01FF | Interŝanĝo de traboradaj agordoj kaj interkonsento pri samtema malfermo |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Konusa NAT-a multiporta traborado                                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simetria NAT: paŝa prognozo kaj porta skuro                             |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP samtema malfermo                                                    |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Aplikiga propriga etendo                                                |

### `PeerEndpoint` kaj `EndpointKind`

`EndpointKind` estas `Direct`, `Relay`, `Ssh` aŭ `Custom(u8)`, kaj indikas la suban reton por la lanĉo de la kontrolkanalo. `PeerEndpoint { kind, addr }` stocas opakajn adresbytojn; `new(kind, addr)`, `direct`, `relay`, `ssh` servas al konstruo; la supro de la adreso estas `MAX_ENDPOINT_LEN` (1024 bajtoj).

### `ControlChannel`

Establiĝinta kontrolkanalo bezonas nur reali kvar asinkronajn metodojn:

- `remote_endpoint()`: adreso de la kontraŭa fino.
- `send(&ControlMsg)`: sendu unu mesaĝon.
- `recv()`: ricevu la sekvan mesaĝon; kiam la kanalo estas fermita, revenu `Closed`.
- `close()`: fermu la kanalon.

La revenigata futuro ne portas la `Send`-limigon; la modelo de unu fadeno per kerno povas ĝin rekte uzi.

### Kodi/dekodi de ŝarĝoj

- `encode_payload_vec(value)`: kodas rekte sur la heap, forigante la provizoran bufron.
- `decode_payload::<T>(payload)`: dekodas la plenan ŝarĝon, rifuzante la sekvajn bajtojn.

### Eraroj

`Error` kovras kododekodajn erarojn `Codec`, I/O-erarojn `Io`, proprajn erarojn `Custom`, kanalan fermon `Closed`, longan superlimon `TooLarge`, mesaĝtipan nekonkordon `UnexpectedKind { expected, got }` kaj tempolimon `Timeout`.
