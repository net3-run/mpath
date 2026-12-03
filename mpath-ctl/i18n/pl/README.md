# Rozdzielone komunikaty płaszczyzny sterowania

Definiuje abstrakcję kanału uruchamiania i sygnalizacji płaszczyzny sterowania. Warstwa wyższa jedynie wysyła i odbiera koperty `ControlMsg` oraz adresy `PeerEndpoint`; nie musi znać NAT, przebijania NAT ani typów płaszczyzny danych. Po zmianie warstwy bazowej na SSH, przekaźnik lub transport niestandardowy kod warstwy protokołu pozostaje bez zmian.

Wiadomości są kierowane na podstawie przestrzeni nazw, do której należy `kind`, a `req_id` kojarzy żądania z odpowiedziami; ładunek może przenosić dowolny typ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Użycie i interfejs

```rust
//! Demonstruje wymianę ControlMsg między dwoma kanałami sterującymi w pamięci oraz kodowanie i dekodowanie punktów końcowych i ładunków.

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

// Waker bez operacji: przyszłość kanału w pamięci jest zawsze natychmiast gotowa
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable z pustą implementacją nie dereferencjonuje wskaźnika data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("kanał w pamięci nie zawiesza się"),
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

  // Dowolny typ mpath-codec można zakodować jako ładunek komunikatu sterującego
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

`ControlMsg { kind, req_id, payload }` to jedyna koperta przesyłana w sieci. Kodowanie to `[u16 kind | u32 req_id | varint długość | payload]`, limit ładunku `MAX_MSG_PAYLOAD` (64 KiB), przekroczenie zwraca błąd.

`new(kind, req_id, payload)` tworzy komunikat; `in_namespace(&RangeInclusive<u16>)` sprawdza, czy `kind` należy do podanej przestrzeni nazw.

### Przestrzenie nazw

| Stała           | Zakres          | Przeznaczenie                                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Uzgadnianie sesji i negocjacja metadanych wielościeżkowych                  |
| `NS_PUNCH`      | 0x0100..=0x01FF | Wymiana konfiguracji przebijania NAT i koordynacja jednoczesnego otwierania |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Przebijanie wieloportowe dla NAT stożkowego                                 |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predykcja kroków i skanowanie portów dla symetrycznego NAT                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Jednoczesne otwieranie TCP                                                  |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Niestandardowe rozszerzenia aplikacji                                       |

### `PeerEndpoint` i `EndpointKind`

`EndpointKind` to `Direct`, `Relay`, `Ssh` lub `Custom(u8)` i określa sieć bazową uruchamiającą kanał sterujący. `PeerEndpoint { kind, addr }` przechowuje nieprzezroczyste bajty adresu; `new(kind, addr)`, `direct`, `relay`, `ssh` służą do konstruowania; limit adresu `MAX_ENDPOINT_LEN` (1024 bajty).

### `ControlChannel`

Ustanowiony kanał sterujący musi implementować tylko cztery metody asynchroniczne:

- `remote_endpoint()`: adres drugiej strony.
- `send(&ControlMsg)`: wysyła komunikat.
- `recv()`: odbiera następny komunikat; gdy kanał jest zamknięty, zwraca `Closed`.
- `close()`: zamyka kanał.

Zwracane future nie ma ograniczenia `Send`; model jednego wątku na rdzeń może z niego korzystać bezpośrednio.

### Kodowanie i dekodowanie ładunku

- `encode_payload_vec(value)`: koduje bezpośrednio na stercie, oszczędzając bufor tymczasowy.
- `decode_payload::<T>(payload)`: dekoduje pełny ładunek, odrzucając końcowe bajty.

### Błędy

`Error` obejmuje błędy kodowania i dekodowania `Codec`, błędy I/O `Io`, błędy niestandardowe `Custom`, zamknięcie kanału `Closed`, przekroczenie długości `TooLarge`, niezgodność typu komunikatu `UnexpectedKind { expected, got }` oraz przekroczenie limitu czasu `Timeout`.
