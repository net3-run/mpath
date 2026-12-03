# Aðskilin skilaboð stjórnflatarins

Skilgreinir almenn viðmót fyrir ræsingu stjórnflatar og merkjarrásir. Efri lög senda og taka einungis við `ControlMsg`-umslögum og `PeerEndpoint`-vistföngum og þurfa ekki að þekkja NAT, gatagerð eða gerð gagnaflatar; þegar undirliggjandi lagi er skipt út fyrir SSH, gagnamiðlun eða sérsniðinn flutning er kóði samskiptareglulagsins óbreyttur.

Skilaboðum er beint áfram samkvæmt nafnarýminu sem `kind` tilheyrir og `req_id` tengir beiðnir við svör; gagnahlaðan getur innihaldið hvaða gerð sem er sem [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) styður.

## Notkun og viðmót

```rust
//! Sýnir hvernig tvær stjórnrrásir í minni skiptast á ControlMsg og endapunktar og gagnahlaða eru kóðuð og afkóðuð.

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

// Aðgerðarlaus waker: future minnisrásarinnar er alltaf strax tilbúið
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable tómu útfærslunnar afvísar ekki data-bendanum
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Minnisrásin getur ekki verið í bið"),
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

  // Allar mpath-codec-gerðir má kóða sem gagnahlaða stjórnskilaboða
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

`ControlMsg { kind, req_id, payload }` er eina umslagið sem fer yfir línuna. Það er kóðað sem `[u16 kind | u32 req_id | varint lengd | payload]`. Gagnahlaða er takmörkuð við `MAX_MSG_PAYLOAD` (64 KiB) og villu er skilað ef hún fer yfir þau mörk.

`new(kind, req_id, payload)` býr til skilaboð; `in_namespace(&RangeInclusive<u16>)` athugar hvort `kind` liggi innan tiltekns nafnarýmis.

### Nafnarými

| Fasti           | Bil             | Notkun                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Handslag setu og samningur um fjölleiðalýsigögn                 |
| `NS_PUNCH`      | 0x0100..=0x01FF | Skipti á stillingum fyrir gatagerð og samræming samtímisopnunar |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Gatagerð með mörgum gáttum fyrir keilulagað NAT                 |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Skrefspá fyrir samhverft NAT og gáttaskönnun                    |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Samtímisopnun TCP                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Sérsniðnar viðbætur forrita                                     |

### `PeerEndpoint` og `EndpointKind`

`EndpointKind` er `Direct`, `Relay`, `Ssh` eða `Custom(u8)` og tilgreinir undirliggjandi net sem notað er til að ræsa stjórnrrásina. `PeerEndpoint { kind, addr }` geymir ógagnsæ bæti vistfangs og `new(kind, addr)`, `direct`, `relay` og `ssh` eru notuð til að búa það til; hámarkslengd vistfangs er `MAX_ENDPOINT_LEN` (1024 bæti).

### `ControlChannel`

Stofnuð stjórnrrás þarf aðeins að útfæra fjórar async-aðferðir:

- `remote_endpoint()`: vistfang gagnaðila.
- `send(&ControlMsg)`: sendir eitt skilaboð.
- `recv()`: tekur við næstu skilaboðum og skilar `Closed` þegar rásinni er lokað.
- `close()`: lokar rásinni.

Future sem aðferðirnar skila hafa engin `Send`-skilyrði og er hægt að nota þau beint í líkani með einum þráði á hvern kjarna.

### Kóðun og afkóðun gagnahlaða

- `encode_payload_vec(value)`: kóðar beint á hrúguna og útilokar þörf fyrir tímabundið biðminni.
- `decode_payload::<T>(payload)`: afkóðar gagnahlaðuna að fullu og hafnar bætum sem koma á eftir.

### Villur

`Error` nær yfir kóðunar- og afkóðunarvillur `Codec`, I/O-villur `Io`, sérsniðnar villur `Custom`, lokun rásar `Closed`, stærð yfir leyfðum mörkum `TooLarge`, óvænta skilaboðagerð `UnexpectedKind { expected, got }` og yfirfarin tímamörk `Timeout`.
