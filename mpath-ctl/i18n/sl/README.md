# Razvezana sporočila kontrolne ravnine

Definira zagon kontrolne ravni in abstrakcijo signalnega kanala. Zgornje plasti samo pošiljajo in prejemajo ovojnice `ControlMsg` ter naslove `PeerEndpoint`, brez potrebe po poznavanju NAT-a, odpiranju lukenj ali vrst podatkovne ravni; ko se spodnja plast zamenja s SSH, posredovanjem ali prilagojenim prenosom, koda protokolske plasti ostane nespremenjena.

Sporočila se usmerjajo po imenski prostoru, ki mu pripada vrednost `kind`, z `req_id` se povežeta zahtevka in odgovor; platišče lahko vsebuje poljubno vrsto [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Uporaba in vmesniki

```rust
//! Primer: dva spominska kontrolna kanala izmenjujeta sporočila ControlMsg ter kodirata in odkodirujeta končne točke in platišča.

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

// Waker brez dejanja: Future spominskega kanala je vedno takoj pripravljen
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // VARNOST: prazna implementacija vtablice ne bo razrešila kazalnika `data`
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Spominski kanal nikoli ni v čakanju"),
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

  // Poljubno vrsto mpath-codec je mogoče kodirati kot platišče kontrolnega sporočila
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

`ControlMsg { kind, req_id, payload }` je edina ovojnica na povezavi. Kodira se kot `[u16 kind | u32 req_id | varint dolžina | payload]`, omejitev platišča `MAX_MSG_PAYLOAD` (64 KiB), prekoračenje vrne napako.

`new(kind, req_id, payload)` zgradi sporočilo; `in_namespace(&RangeInclusive<u16>)` preveri, ali `kind` pade v določeni imenski prostor.

### Imenski prostori

| Konstanta       | Interval        | Namen                                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | ročanje seje in dogovor o metapodatkih večpotebnih povezav                   |
| `NS_PUNCH`      | 0x0100..=0x01FF | izmenjava nastavitev za odpiranje lukenj in usklajevanje hkratnega odpiranja |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | večportno odpiranje lukenj za stožčasti NAT                                  |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | korakna predikcija in raziskovanje portov za simetrični NAT                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | hkratno odpiranje TCP                                                        |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | prilagojena razširitev aplikacije                                            |

### `PeerEndpoint` in `EndpointKind`

`EndpointKind` je `Direct`, `Relay`, `Ssh` ali `Custom(u8)` in predstavlja spodnjo omrežno plast za vzpostavitev kontrolnega kanala. `PeerEndpoint { kind, addr }` shranjuje neprozojne byte naslova; `new(kind, addr)`, `direct`, `relay`, `ssh` služijo za konstrukcijo; omejitev naslova `MAX_ENDPOINT_LEN` (1024 bajtov).

### `ControlChannel`

Vzpostavljen kontrolni kanal zahteva izvedbo le štirih asinhronih metod:

- `remote_endpoint()`: naslov oddaljene končne točke.
- `send(&ControlMsg)`: pošlje eno sporočilo.
- `recv()`: prejme naslednje sporočilo, ob zaprtju kanala vrne `Closed`.
- `close()`: zapre kanal.

Vrnjeni Future ne zahteva omejitve `Send`, kar omogoča neposredno uporabo v modelu ene niti na jedro.

### Kodiranje in odkodiranje platišča

- `encode_payload_vec(value)`: kodira neposredno v kopnem pomnilniku, brez potrebe po začasnem medpomnilniku.
- `decode_payload::<T>(payload)`: odkodira celotno platišče, zavrne odvečne byte na koncu.

### Napake

`Error` pokriva napake kodiranja `Codec`, napake I/O `Io`, prilagojene napake `Custom`, zaprt kanal `Closed`, prekoračitev dolžine `TooLarge`, nepričakovan tip sporočila `UnexpectedKind { expected, got }` in časovno iztekanje `Timeout`.
