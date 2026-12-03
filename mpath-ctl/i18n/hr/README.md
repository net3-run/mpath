# Razdvojene poruke kontrolne ravnine

Definira apstrakciju pokretanja kontrolne ravnine i signalnih kanala. Gornji slojevi samo šalju i primaju omotnice `ControlMsg` i adrese `PeerEndpoint` i ne moraju poznavati NAT, probijanje rupa ni tipove podatkovne ravnine; kada se podloga zamijeni SSH-om, relejem ili prilagođenim prijenosom, kod protokolskog sloja ostaje nepromijenjen.

Poruke se usmjeravaju prema nazivnom prostoru kojem pripada `kind`, a `req_id` povezuje zahtjeve i odgovore; korisni teret može nositi bilo koji tip [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Upotreba i sučelje

```rust
//! Prikazuje razmjenu ControlMsg između dvaju memorijskih kontrolnih kanala te kodiranje i dekodiranje endpointa i korisnog tereta.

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

// Waker bez operacije: future memorijskog kanala uvijek je odmah spreman
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable prazne implementacije neće dereferencirati pokazivač data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Memorijski kanal se neće suspendirati"),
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

  // Bilo koji tip mpath-codec može se kodirati kao korisni teret kontrolne poruke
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

`ControlMsg { kind, req_id, payload }` jedina je mrežna omotnica. Kodira se kao `[u16 kind | u32 req_id | varint duljina | payload]`, s gornjom granicom korisnog tereta `MAX_MSG_PAYLOAD` (64 KiB); prekoračenje vraća pogrešku.

`new(kind, req_id, payload)` konstruira poruku; `in_namespace(&RangeInclusive<u16>)` provjerava nalazi li se `kind` unutar zadanog nazivnog prostora.

### Nazivni prostor

| Konstanta       | Raspon          | Namjena                                                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Rukovanje sesijom i pregovaranje metapodataka višestaznog prijenosa        |
| `NS_PUNCH`      | 0x0100..=0x01FF | Razmjena konfiguracije probijanja rupa i koordinacija istodobnog otvaranja |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Višeportno probijanje rupa kroz konusni NAT                                |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predviđanje koraka i skeniranje portova kroz simetrični NAT                |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP istodobno otvaranje                                                    |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Prilagođena proširenja aplikacije                                          |

### `PeerEndpoint` i `EndpointKind`

`EndpointKind` je `Direct`, `Relay`, `Ssh` ili `Custom(u8)` i označava temeljnu mrežu za pokretanje kontrolnog kanala. `PeerEndpoint { kind, addr }` čuva neprozirne bajtove adrese; `new(kind, addr)`, `direct`, `relay` i `ssh` služe za konstrukciju; gornja granica adrese je `MAX_ENDPOINT_LEN` (1024 bajta).

### `ControlChannel`

Za uspostavljeni kontrolni kanal dovoljno je implementirati četiri asinkrone metode:

- `remote_endpoint()`: adresa druge strane.
- `send(&ControlMsg)`: šalje jednu poruku.
- `recv()`: prima sljedeću poruku; kada se kanal zatvori, vraća `Closed`.
- `close()`: zatvara kanal.

Vraćeni future nema ograničenje `Send` i može se izravno koristiti u modelu s jednom dretvom po jezgri.

### Kodiranje i dekodiranje korisnog tereta

- `encode_payload_vec(value)`: kodira izravno na hrpi i izbjegava privremeni međuspremnik.
- `decode_payload::<T>(payload)`: dekodira cijeli korisni teret i odbija završne bajtove.

### Pogreške

`Error` obuhvaća pogreške kodiranja/dekodiranja `Codec`, I/O pogrešku `Io`, prilagođenu pogrešku `Custom`, zatvaranje kanala `Closed`, prekoračenje duljine `TooLarge`, nepodudarnost tipa poruke `UnexpectedKind { expected, got }` i istek vremena `Timeout`.
