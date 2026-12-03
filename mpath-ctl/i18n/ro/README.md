# Mesaje ale planului de control decuplate

Definește abstracția canalului de pornire și semnalizare al planului de control. Straturile superioare doar trimit și primesc plicuri `ControlMsg` și adrese `PeerEndpoint`, fără a fi nevoite să cunoască NAT, perforarea NAT sau tipurile planului de date; la înlocuirea stratului de bază cu SSH, relay sau transport personalizat, codul stratului de protocol rămâne neschimbat.

Mesajele sunt rutate după spațiul de nume căruia îi aparține `kind`, iar `req_id` asociază cererea cu răspunsul; payload-ul poate transporta orice tip [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Utilizare și interfață

```rust
//! Demonstrează schimbul de ControlMsg între două canale de control în memorie și codifică/decodifică endpoint-uri și payload-uri.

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

// Waker fără operații: future-ul canalului în memorie este întotdeauna gata imediat
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable-ul cu implementare vidă nu dereferențiază pointerul data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("canalul în memorie nu se suspendă"),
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

  // Orice tip mpath-codec poate fi codificat ca payload al unui mesaj de control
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

`ControlMsg { kind, req_id, payload }` este singurul plic de pe rețea. Este codificat ca `[u16 kind | u32 req_id | varint lungime | payload]`, iar limita payload-ului este `MAX_MSG_PAYLOAD` (64 KiB); depășirea limitei returnează o eroare.

`new(kind, req_id, payload)` construiește mesajul; `in_namespace(&RangeInclusive<u16>)` determină dacă `kind` se află în spațiul de nume specificat.

### Spații de nume

| Constantă       | Interval        | Utilizare                                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Handshake de sesiune și negocierea metadatelor multi-cale                        |
| `NS_PUNCH`      | 0x0100..=0x01FF | Schimb de configurare pentru perforarea NAT și coordonarea deschiderii simultane |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perforare NAT conică pe mai multe porturi                                        |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predicția pașilor pentru NAT simetric și scanarea porturilor                     |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Deschidere simultană TCP                                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extensii personalizate ale aplicației                                            |

### `PeerEndpoint` și `EndpointKind`

`EndpointKind` este `Direct`, `Relay`, `Ssh` sau `Custom(u8)` și reprezintă rețeaua subiacentă pentru pornirea canalului de control. `PeerEndpoint { kind, addr }` stochează octeți de adresă opaci; `new(kind, addr)`, `direct`, `relay`, `ssh` sunt folosite pentru construire; limita adresei este `MAX_ENDPOINT_LEN` (1024 de octeți).

### `ControlChannel`

Canalul de control deja stabilit trebuie să implementeze doar patru metode asincrone:

- `remote_endpoint()`: adresa peer-ului.
- `send(&ControlMsg)`: trimite un mesaj.
- `recv()`: primește următorul mesaj; când canalul este închis returnează `Closed`.
- `close()`: închide canalul.

Future-ul returnat nu are constrângerea `Send` și poate fi folosit direct în modelul unui fir de execuție per nucleu.

### Codificarea și decodificarea payload-ului

- `encode_payload_vec(value)`: codifică direct pe heap, eliminând bufferul temporar.
- `decode_payload::<T>(payload)`: decodifică payload-ul complet și respinge octeții suplimentari de la sfârșit.

### Erori

`Error` acoperă eroarea de codificare/decodificare `Codec`, eroarea I/O `Io`, eroarea personalizată `Custom`, canalul închis `Closed`, depășirea limitei de lungime `TooLarge`, tipul de mesaj nepotrivit `UnexpectedKind { expected, got }` și timeout-ul `Timeout`.
