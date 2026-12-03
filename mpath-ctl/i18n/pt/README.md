# Mensagens desacopladas do plano de controle

Define a abstração de inicialização do plano de controle e do canal de sinalização. A camada superior apenas envia e recebe envelopes `ControlMsg` e endereços `PeerEndpoint`, sem necessidade de conhecer NAT, perfuração de portas ou tipos de plano de dados; ao substituir a camada subjacente por SSH, retransmissão ou transmissão personalizada, o código da camada de protocolo permanece inalterado.

As mensagens são roteadas pelo namespace ao qual o `kind` pertence, usando `req_id` para associar requisições e respostas; a carga útil pode transportar qualquer tipo [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Uso e interface

```rust
//! Demonstra a troca de ControlMsg entre dois canais de controle em memória, com codificação e decodificação de endpoints e cargas úteis.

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

// waker inoperante: o future do canal em memória está sempre imediatamente pronto
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: a vtable de implementação vazia não faz referência ao ponteiro data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("o canal em memória não suspende"),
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

  // Qualquer tipo mpath-codec pode ser codificado como carga útil de mensagem de controle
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

`ControlMsg { kind, req_id, payload }` é o único envelope na rede. A codificação é `[u16 kind | u32 req_id | varint comprimento | payload]`, com limite de carga útil `MAX_MSG_PAYLOAD` (64 KiB); excedê-lo retorna erro.

`new(kind, req_id, payload)` constrói a mensagem; `in_namespace(&RangeInclusive<u16>)` verifica se `kind` pertence ao namespace especificado.

### Namespaces

| Constante       | Intervalo       | Uso                                                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Negociação de handshake de sessão e metadados de multipath                         |
| `NS_PUNCH`      | 0x0100..=0x01FF | Troca de configuração de perfuração de portas e coordenação de abertura simultânea |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perfuração multiporta em NAT cônico                                                |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Previsão de passos e varredura de portas em NAT simétrico                          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Abertura simultânea em TCP                                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extensão personalizada da aplicação                                                |

### `PeerEndpoint` e `EndpointKind`

`EndpointKind` pode ser `Direct`, `Relay`, `Ssh` ou `Custom(u8)`, representando a rede subjacente para iniciar o canal de controle. `PeerEndpoint { kind, addr }` armazena bytes de endereço opacos; `new(kind, addr)`, `direct`, `relay`, `ssh` são usados para construção; o limite de endereço é `MAX_ENDPOINT_LEN` (1024 bytes).

### `ControlChannel`

Um canal de controle estabelecido precisa implementar apenas quatro métodos assíncronos:

- `remote_endpoint()`: endereço do par.
- `send(&ControlMsg)`: envia uma mensagem.
- `recv()`: recebe a próxima mensagem; retorna `Closed` quando o canal é fechado.
- `close()`: fecha o canal.

O future retornado não possui a restrição `Send`, podendo ser usado diretamente em modelos de uma thread por núcleo.

### Codificação e decodificação de carga útil

- `encode_payload_vec(value)`: codifica diretamente no heap, eliminando buffers temporários.
- `decode_payload::<T>(payload)`: decodifica a carga útil completa, rejeitando bytes extras.

### Erros

`Error` cobre erros de codificação/decodificação `Codec`, erros de E/S `Io`, erros personalizados `Custom`, fechamento de canal `Closed`, comprimento excedido `TooLarge`, tipo de mensagem inesperado `UnexpectedKind { expected, got }` e tempo limite `Timeout`.
