# Mensaxes desacopladas do plano de control

Define a abstracción das canles de inicio e sinalización do plano de control. As capas superiores só envían e reciben sobres `ControlMsg` e enderezos `PeerEndpoint`, sen necesidade de coñecer NAT, perforación de buratos ou tipos de plano de datos; ao cambiar a capa inferior por SSH, retransmisión ou un transporte personalizado, o código da capa de protocolo non cambia.

As mensaxes encamíñanse segundo o espazo de nomes ao que pertence `kind`, e `req_id` asocia solicitudes e respostas; a carga útil pode conter calquera tipo de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Uso e interface

```rust
//! Demostra dúas canles de control en memoria intercambiando ControlMsg, e codificando/decodificando extremos e cargas útiles.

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

// Waker sen operación: o future das canles en memoria está sempre listo de inmediato
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: a vtable de implementación baleira non desreferencia o punteiro data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("as canles en memoria non quedan pendentes"),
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

  // Calquera tipo de mpath-codec pódese codificar como carga útil dunha mensaxe de control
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

`ControlMsg { kind, req_id, payload }` é o único sobre de transmisión. Codifícase como `[u16 kind | u32 req_id | varint lonxitude | payload]`, cun límite de carga útil de `MAX_MSG_PAYLOAD` (64 KiB); se se excede, devólvese un erro.

`new(kind, req_id, payload)` constrúe unha mensaxe; `in_namespace(&RangeInclusive<u16>)` determina se `kind` está dentro do espazo de nomes indicado.

### Espazos de nomes

| Constante       | Intervalo       | Uso                                                                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Aperto de mans de sesión e negociación de metadatos de multirruta                            |
| `NS_PUNCH`      | 0x0100..=0x01FF | Intercambio de configuración de perforación de buratos e coordinación de apertura simultánea |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perforación de buratos multipuerto en NAT de cono                                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predición de pasos e escaneo de portos en NAT simétrico                                      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Apertura simultánea de TCP                                                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extensións personalizadas da aplicación                                                      |

### `PeerEndpoint` e `EndpointKind`

`EndpointKind` é `Direct`, `Relay`, `Ssh` ou `Custom(u8)`, e representa a rede subxacente que inicia a canle de control. `PeerEndpoint { kind, addr }` garda bytes de enderezo opacos; `new(kind, addr)`, `direct`, `relay` e `ssh` úsanse para construír; o límite de enderezo é `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

Unha canle de control establecida só precisa implementar catro métodos asíncronos:

- `remote_endpoint()`: enderezo do par.
- `send(&ControlMsg)`: envía unha mensaxe.
- `recv()`: recibe a seguinte mensaxe; cando a canle se pecha, devolve `Closed`.
- `close()`: pecha a canle.

O future devolto non leva a restrición `Send`, polo que o modelo de un fío por núcleo pode usalo directamente.

### Codificación e decodificación da carga útil

- `encode_payload_vec(value)`: codifica directamente no heap, sen necesidade dun búfer temporal.
- `decode_payload::<T>(payload)`: decodifica a carga útil completa e rexeita bytes sobrantes ao final.

### Erros

`Error` abrangue o erro de codificación/decodificación `Codec`, o erro de E/S `Io`, o erro personalizado `Custom`, a canle pechada `Closed`, a lonxitude excesiva `TooLarge`, o tipo de mensaxe non coincidente `UnexpectedKind { expected, got }` e o tempo de espera esgotado `Timeout`.
