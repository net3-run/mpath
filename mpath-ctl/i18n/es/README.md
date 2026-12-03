# Mensajes del plano de control desacoplados

Define la abstracción de inicio del plano de control y del canal de señalización. La capa superior solo envía y recibe sobres `ControlMsg` y direcciones `PeerEndpoint`, sin necesidad de conocer el tipo de NAT, perforación ni plano de datos; al sustituir la capa inferior por SSH, retransmisión o un transporte personalizado, el código de la capa de protocolo permanece inalterado.

Los mensajes se enrutan según el espacio de nombres al que pertenece `kind`, y `req_id` asocia solicitudes con respuestas; la carga útil puede transportar cualquier tipo de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Uso e interfaz

```rust
//! Demuestra el intercambio de ControlMsg entre dos canales de control en memoria, y la codificación y decodificación de puntos extremos y cargas útiles.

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

// waker sin operación: el future del canal en memoria siempre está listo de inmediato
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: la vtable de la implementación vacía no desreferencia la puntera data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("El canal en memoria no se suspende"),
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

  // Cualquier tipo de mpath-codec puede codificarse como carga útil de un mensaje de control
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

`ControlMsg { kind, req_id, payload }` es el único sobre en línea. Se codifica como `[u16 kind | u32 req_id | varint longitud | payload]`, con un límite de carga útil de `MAX_MSG_PAYLOAD` (64 KiB); superar este límite devuelve un error.

`new(kind, req_id, payload)` construye el mensaje; `in_namespace(&RangeInclusive<u16>)` determina si `kind` pertenece al espacio de nombres indicado.

### Espacios de nombres

| Constante       | Intervalo       | Uso                                                                               |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Negociación de handshake de sesión y metadatos multipath                          |
| `NS_PUNCH`      | 0x0100..=0x01FF | Intercambio de configuración de perforación y coordinación de apertura simultánea |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perforación multipuerto con NAT cónico                                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Predicción por pasos y escaneo de puertos con NAT simétrico                       |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Apertura simultánea TCP                                                           |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extensiones personalizadas de la aplicación                                       |

### `PeerEndpoint` y `EndpointKind`

`EndpointKind` puede ser `Direct`, `Relay`, `Ssh` o `Custom(u8)`, e indica la red subyacente para establecer el canal de control. `PeerEndpoint { kind, addr }` almacena bytes de dirección opacos; `new(kind, addr)`, `direct`, `relay` y `ssh` se usan para su construcción; el límite de dirección es `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

El canal de control establecido solo requiere implementar cuatro métodos asíncronos:

- `remote_endpoint()`: dirección del extremo remoto.
- `send(&ControlMsg)`: envía un mensaje.
- `recv()`: recibe el siguiente mensaje; devuelve `Closed` cuando el canal se cierra.
- `close()`: cierra el canal.

El future devuelto no tiene la restricción `Send`; el modelo de hilo por núcleo puede usarlo directamente.

### Codificación y decodificación de la carga útil

- `encode_payload_vec(value)`: codifica directamente en el montón, evitando búferes temporales.
- `decode_payload::<T>(payload)`: decodifica la carga útil completa y rechaza los bytes adicionales al final.

### Errores

`Error` abarca errores de codificación y decodificación `Codec`, errores de E/S `Io`, errores personalizados `Custom`, cierre del canal `Closed`, longitud excedida `TooLarge`, tipo de mensaje inesperado `UnexpectedKind { expected, got }` y tiempo de espera agotado `Timeout`.
