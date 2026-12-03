# Missatges del pla de control desacoblat

Defineix les abstraccions per a l'arrencada del pla de control i els canals de senyalització. Les capes superiors només envien i reben sobres `ControlMsg` i adreces `PeerEndpoint`, sense haver de conèixer el NAT, la perforació de NAT ni el tipus de pla de dades; quan la capa subjacent se substitueix per SSH, un relé o un transport personalitzat, el codi de la capa de protocol no canvia.

Els missatges s'encaminen segons l'espai de noms al qual pertany `kind`, i `req_id` s'utilitza per associar peticions i respostes; la càrrega útil pot contenir qualsevol tipus de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Ús i interfícies

```rust
//! Demostra l'intercanvi de ControlMsg entre dos canals de control en memòria i la codificació i descodificació de punts d'extrem i càrregues útils.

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

// Waker sense cap operació: el future del canal en memòria sempre està a punt immediatament
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: la vtable de la implementació buida no desreferencia mai el punter data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("un canal en memòria no es pot suspendre"),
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

  // Qualsevol tipus de mpath-codec es pot codificar com a càrrega útil d'un missatge de control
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

`ControlMsg { kind, req_id, payload }` és l'únic sobre que es transmet per la xarxa. Es codifica com a `[u16 kind | u32 req_id | varint longitud | payload]`; la càrrega útil està limitada a `MAX_MSG_PAYLOAD` (64 KiB) i, si se supera el límit, es retorna un error.

`new(kind, req_id, payload)` construeix un missatge; `in_namespace(&RangeInclusive<u16>)` determina si `kind` es troba dins de l'espai de noms especificat.

### Espais de noms

| Constant        | Interval        | Finalitat                                                                           |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Establiment de sessió i negociació de metadades multiruta                           |
| `NS_PUNCH`      | 0x0100..=0x01FF | Intercanvi de configuració de perforació NAT i coordinació de l'obertura simultània |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perforació multiport en NAT cònic                                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predicció esglaonada i exploració de ports en NAT simètric                          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Obertura simultània de TCP                                                          |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extensions personalitzades de l'aplicació                                           |

### `PeerEndpoint` i `EndpointKind`

`EndpointKind` pot ser `Direct`, `Relay`, `Ssh` o `Custom(u8)` i indica la xarxa subjacent amb què s'inicia el canal de control. `PeerEndpoint { kind, addr }` desa els bytes d'una adreça opaca; `new(kind, addr)`, `direct`, `relay` i `ssh` serveixen per construir-lo. La mida màxima de l'adreça és `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

Un canal de control ja establert només ha d'implementar quatre mètodes asíncrons:

- `remote_endpoint()`: adreça del punt d'extrem remot.
- `send(&ControlMsg)`: envia un missatge.
- `recv()`: rep el missatge següent i retorna `Closed` quan el canal es tanca.
- `close()`: tanca el canal.

Els future retornats no imposen la restricció `Send` i es poden fer servir directament en el model d'un fil per nucli.

### Codificació i descodificació de la càrrega útil

- `encode_payload_vec(value)`: codifica directament al heap i evita una memòria intermèdia temporal.
- `decode_payload::<T>(payload)`: descodifica la càrrega útil completa i rebutja els bytes addicionals al final.

### Errors

`Error` inclou els errors de codificació i descodificació `Codec`, els errors d'E/S `Io`, els errors personalitzats `Custom`, el tancament del canal `Closed`, el límit de longitud superat `TooLarge`, un tipus de missatge inesperat `UnexpectedKind { expected, got }` i el temps d'espera esgotat `Timeout`.
