# Kontrol-planoaren mezu desakoplatuak

Kontrol-planoaren abiarazte eta seinaleztapen kanalen abstrakzioa definitzen du. Goiko geruzek `ControlMsg` gutun-azalak eta `PeerEndpoint` helbideak baino ez dituzte bidaltzen eta jasotzen; ez dute NAT, zulaketa edo datu-planoaren mota ezagutu behar; azpikoa SSH, errele edo garraio pertsonalizatu batekin ordezkatzean, protokolo-geruzako kodea ez da aldatzen.

Mezuak `kind` dagokion izen-espazioaren arabera bideratzen dira, eta `req_id` erabiltzen da eskaerak eta erantzunak lotzeko; kargak edozein [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) mota eraman dezake.

## Erabilera eta interfazea

```rust
//! Bi memoria-kontrol kanalek ControlMsg trukatzen dutela eta muturrak eta karga kodetzen eta deskodetzen dituztela erakusten du.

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

// Waker hutsa: memoria-kanalaren future-a beti dago berehala prest
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: inplementazio hutsaren vtable-ak ez du data erakuslea deserreferentziatzen
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Memoria-kanala ez da inoiz suspenditzen"),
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

  // Edozein mpath-codec mota kontrola-mezuaren karga gisa kodetu daiteke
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

`ControlMsg { kind, req_id, payload }` da lineako gutun-azal bakarra. `[u16 kind | u32 req_id | varint luzera | payload]` gisa kodetzen da; kargaren gehienezko tamaina `MAX_MSG_PAYLOAD` da (64 KiB), eta muga gainditzen bada, errorea itzultzen du.

`new(kind, req_id, payload)` mezu bat eraikitzen du; `in_namespace(&RangeInclusive<u16>)` funtzioak `kind` zehaztutako izen-espazioaren barruan dagoen zehazten du.

### Izen-espazioa

| Konstantea      | Tartea          | Erabilera                                                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Saioaren handshake-a eta bide anitzeko metadatuen negoziazioa            |
| `NS_PUNCH`      | 0x0100..=0x01FF | Zulaketaren konfigurazio-trukea eta aldi bereko irekieraren koordinazioa |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | NAT konikoaren ataka anitzeko zulaketa                                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | NAT simetrikoaren urrats-iragarpena eta ataka-eskanerra                  |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCPren aldi bereko irekiera                                              |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Aplikazioaren luzapen pertsonalizatuak                                   |

### `PeerEndpoint` eta `EndpointKind`

`EndpointKind` `Direct`, `Relay`, `Ssh` edo `Custom(u8)` da, eta kontrol-kanala abiarazten duen azpiko sarea adierazten du. `PeerEndpoint { kind, addr }`(e)k helbide-byte opakuak gordetzen ditu; `new(kind, addr)`, `direct`, `relay` eta `ssh` eraikitzeko erabiltzen dira; helbidearen gehienezko tamaina `MAX_ENDPOINT_LEN` da (1024 byte).

### `ControlChannel`

Ezarritako kontrol-kanalek lau metodo asinkrono baino ez dituzte inplementatu behar:

- `remote_endpoint()`: beste muturreko helbidea.
- `send(&ControlMsg)`: mezu bat bidaltzen du.
- `recv()`: hurrengo mezua jasotzen du; kanala itxita dagoenean `Closed` itzultzen du.
- `close()`: kanala ixten du.

Itzultzen den future-ak ez du `Send` murrizketarik, eta thread-per-core ereduan zuzenean erabil daiteke.

### Kargaren kodetzea eta deskodetzea

- `encode_payload_vec(value)`: zuzenean heap-ean kodetzen du, behin-behineko bufferrik gabe.
- `decode_payload::<T>(payload)`: karga osoa deskodetzen du, atzetik datozen byteak baztertuz.

### Erroreak

`Error`-ek kodetze-deskodetze erroreak `Codec`, I/O erroreak `Io`, errore pertsonalizatuak `Custom`, kanal itxia `Closed`, luzera gaindituta `TooLarge`, mezuen mota desegokia `UnexpectedKind { expected, got }` eta denbora-muga `Timeout` biltzen ditu.
