# Dekupljene poruke kontrolne ravni

Definiše apstrakciju pokretanja kontrolne ravnice i signalizacionog kanala. Gornji sloj samo šalje i prima `ControlMsg` kovertu i `PeerEndpoint` adresu, bez potrebe da zna tipove NAT-a, probijanja ili podataka; kada se donji sloj zameni sa SSH-om, relajem ili prilagođenim transportom, kod protokolskog sloja ostaje nepromenjen.

Poruke se rutiraju po namespaces-u kojem pripada `kind`, a `req_id` povezuje zahtev i odgovor; teret može nositi bilo koji [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tip.

## Upotreba i interfejs

```rust
//! Demonstracija razmene ControlMsg između dva kontrolna kanala u memoriji, kao i kodiranje i dekodiranje endpointova i tereta.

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

// Waker bez operacije: future memorijskog kanala je uvek odmah spreman
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: prazna implementacija vtable-a ne dereferencira data pokazivač
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Memorijski kanal se ne može suspendovati"),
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

  // Bilo koji mpath-codec tip se može kodirati kao teret kontrolne poruke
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

`ControlMsg { kind, req_id, payload }` je jedina koverta na mreži. Kodira se kao `[u16 kind | u32 req_id | varint dužina | payload]`, gornja granica tereta `MAX_MSG_PAYLOAD` (64 KiB), prekoračenje vraća grešku.

`new(kind, req_id, payload)` konstruiše poruku; `in_namespace(&RangeInclusive<u16>)` proverava da li `kind` pripada zadanom namespaces-u.

### Namespaces

| Konstanta       | Interval        | Svrha                                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Uspostavljanje sesije i pregovori metapodataka višestrukih putanja        |
| `NS_PUNCH`      | 0x0100..=0x01FF | Razmena konfiguracije za probijanje i koordinacija istovremenog otvaranja |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Višestruko probijanje za konusni NAT                                      |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predikcija koraka i skeniranje portova za simetrični NAT                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP istovremeno otvaranje                                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Prilagođena proširenja aplikacije                                         |

### `PeerEndpoint` i `EndpointKind`

`EndpointKind` je `Direct`, `Relay`, `Ssh` ili `Custom(u8)`, što označava osnovnu mrežu za pokretanje kontrolnog kanala. `PeerEndpoint { kind, addr }` čuva ne-providne byte adrese; `new(kind, addr)`, `direct`, `relay`, `ssh` služe za konstruisanje; gornja granica adrese `MAX_ENDPOINT_LEN` (1024 bajtova).

### `ControlChannel`

Uspostavljeni kontrolni kanal zahteva implementaciju samo četiri asinhrona metoda:

- `remote_endpoint()`: adresa protivne strane.
- `send(&ControlMsg)`: šalje jednu poruku.
- `recv()`: prima sledeću poruku; vraća `Closed` kada se kanal zatvori.
- `close()`: zatvara kanal.

Vraćeni future nema `Send` ograničenje, pa se može direktno koristiti u modelu po-jedan-nit-po-jezgru.

### Kodiranje i dekodiranje tereta

- `encode_payload_vec(value)`: kodira direktno na heap-u, štedeći privremeni buffer.
- `decode_payload::<T>(payload)`: dekodira ceo teret, odbacujući završne byte.

### Greške

`Error` pokriva greške kodiranja/derekodiranja `Codec`, I/O greške `Io`, prilagođene greške `Custom`, zatvaranje kanala `Closed`, prekoračenje dužine `TooLarge`, neusklađenost tipa poruke `UnexpectedKind { expected, got }` i istek vremena `Timeout`.
