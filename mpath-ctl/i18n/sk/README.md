# Dekuplované správy riadiacej roviny

Definuje abstrakciu spustenia riadiacej roviny a signalizačných kanálov. Vyššie vrstvy iba odosielajú a prijímajú obálku `ControlMsg` a adresy `PeerEndpoint` a nemusia rozumieť NAT, prepichovaniu ani typom dátovej roviny; pri výmene podkladu za SSH, relay alebo vlastný transport sa kód protokolovej vrstvy nemení.

Správy sa smerujú podľa menného priestoru, do ktorého patrí `kind`, a pomocou `req_id` sa spájajú požiadavky s odpoveďami; užitočné zaťaženie môže niesť ľubovoľný typ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Použitie a rozhranie

```rust
//! Ukazuje výmenu ControlMsg medzi dvoma pamäťovými riadiacimi kanálmi a kódovanie a dekódovanie koncových bodov a užitočného zaťaženia.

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

// Waker bez operácie: future pamäťového kanála je vždy okamžite pripravená
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable s prázdnou implementáciou nedereferencuje ukazovateľ data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Pamäťový kanál sa nepozastaví"),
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

  // Akýkoľvek typ mpath-codec možno zakódovať ako užitočné zaťaženie riadiacej správy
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

`ControlMsg { kind, req_id, payload }` je jediná obálka na drôte. Kóduje sa ako `[u16 kind | u32 req_id | varint dĺžka | payload]`, horný limit užitočného zaťaženia je `MAX_MSG_PAYLOAD` (64 KiB); pri prekročení sa vráti chyba.

`new(kind, req_id, payload)` vytvorí správu; `in_namespace(&RangeInclusive<u16>)` určí, či `kind` patrí do zadaného menného priestoru.

### Menný priestor

| Konštanta       | Rozsah          | Použitie                                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Handshake relácie a vyjednávanie metadát viaccestného prenosu          |
| `NS_PUNCH`      | 0x0100..=0x01FF | Výmena konfigurácie prepichovania a koordinácia simultánneho otvorenia |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Viacportové prepichovanie pri kužeľovom NAT                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predikcia krokov a skenovanie portov pri symetrickom NAT               |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Simultánne otvorenie TCP                                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Vlastné rozšírenia aplikácie                                           |

### `PeerEndpoint` a `EndpointKind`

`EndpointKind` je `Direct`, `Relay`, `Ssh` alebo `Custom(u8)` a označuje podkladovú sieť na spustenie riadiaceho kanála. `PeerEndpoint { kind, addr }` uchováva nepriehľadné bajty adresy; na vytvorenie slúžia `new(kind, addr)`, `direct`, `relay`, `ssh`; horný limit adresy je `MAX_ENDPOINT_LEN` (1024 bajtov).

### `ControlChannel`

Nadviazaný riadiaci kanál musí implementovať iba štyri asynchrónne metódy:

- `remote_endpoint()`: adresa protistrany.
- `send(&ControlMsg)`: odošle jednu správu.
- `recv()`: prijme ďalšiu správu; keď je kanál zatvorený, vráti `Closed`.
- `close()`: zatvorí kanál.

Vrátená future nemá obmedzenie `Send`; model s jedným vláknom na jadro ju môže použiť priamo.

### Kódovanie a dekódovanie užitočného zaťaženia

- `encode_payload_vec(value)`: kóduje priamo na halde a vyhne sa dočasnému bufferu.
- `decode_payload::<T>(payload)`: dekóduje celé užitočné zaťaženie a odmietne koncové bajty.

### Chyby

`Error` pokrýva chyby kódovania a dekódovania `Codec`, I/O chybu `Io`, vlastnú chybu `Custom`, zatvorenie kanála `Closed`, prekročenie dĺžky `TooLarge`, nesúlad typu správy `UnexpectedKind { expected, got }` a časový limit `Timeout`.
