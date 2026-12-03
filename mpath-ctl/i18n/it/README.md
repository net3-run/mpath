# Messaggi del piano di controllo disaccoppiati

Definisce l'astrazione per l'avvio del piano di controllo e i canali di segnalazione. I livelli superiori inviano e ricevono solo gli involucri `ControlMsg` e gli indirizzi `PeerEndpoint`, senza dover conoscere NAT, hole punching o tipi di piano dati; quando il livello sottostante viene sostituito con SSH, relay o una trasmissione personalizzata, il codice del livello di protocollo resta invariato.

I messaggi vengono instradati in base allo spazio di nomi a cui appartiene `kind`; `req_id` associa richieste e risposte. Il payload può contenere qualsiasi tipo di [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Uso e interfaccia

```rust
//! Dimostra lo scambio di ControlMsg tra due canali di controllo in memoria e la codifica/decodifica di endpoint e payload.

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

// Waker no-op: i future dei canali in memoria sono sempre immediatamente pronti
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: la vtable dell'implementazione vuota non dereferenzia il puntatore data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("I canali in memoria non si sospendono"),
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

  // Qualsiasi tipo mpath-codec può essere codificato come payload del messaggio di controllo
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

`ControlMsg { kind, req_id, payload }` è l'unico involucro in rete. La codifica è `[u16 kind | u32 req_id | varint lunghezza | payload]`; il payload massimo è `MAX_MSG_PAYLOAD` (64 KiB), oltre il quale viene restituito un errore.

`new(kind, req_id, payload)` costruisce il messaggio; `in_namespace(&RangeInclusive<u16>)` verifica se `kind` appartiene allo spazio di nomi specificato.

### Spazi di nomi

| Costante        | Intervallo      | Uso                                                                                      |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Handshake di sessione e negoziazione metadati multi-path                                 |
| `NS_PUNCH`      | 0x0100..=0x01FF | Scambio di configurazione hole punching e coordinamento della doppia apertura simultanea |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Hole punching multiporta su NAT conica                                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predizione incrementale e scansione porte su NAT simmetrica                              |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Apertura simultanea TCP                                                                  |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Estensioni personalizzate dell'applicazione                                              |

### `PeerEndpoint` e `EndpointKind`

`EndpointKind` può essere `Direct`, `Relay`, `Ssh` o `Custom(u8)` e indica la rete sottostante per l'avvio del canale di controllo. `PeerEndpoint { kind, addr }` conserva i byte dell'indirizzo opachi; `new(kind, addr)`, `direct`, `relay`, `ssh` servono per la costruzione; la lunghezza massima dell'indirizzo è `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Un canale di controllo già instanziato richiede solo l'implementazione di quattro metodi asincroni:

- `remote_endpoint()`: indirizzo del peer.
- `send(&ControlMsg)`: invia un messaggio.
- `recv()`: riceve il messaggio successivo; restituisce `Closed` quando il canale è chiuso.
- `close()`: chiude il canale.

I future restituiti non sono soggetti al vincolo `Send`; il modello one-thread-per-core può utilizzarli direttamente.

### Codifica/decodifica del payload

- `encode_payload_vec(value)`: codifica direttamente in heap, evitando buffer temporanei.
- `decode_payload::<T>(payload)`: decodifica l'intero payload, rifiutando eventuali byte residui.

### Errori

`Error` copre errori di codifica/decodifica `Codec`, errori I/O `Io`, errori personalizzati `Custom`, chiusura del canale `Closed`, superamento della lunghezza massima `TooLarge`, tipo di messaggio inatteso `UnexpectedKind { expected, got }` e timeout `Timeout`.
