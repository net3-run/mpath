# Lahutatud juhtimistasandi sõnumid

Määratleb kontrolltasandi käivitamise ja signaalimiskanali abstraktsiooni. Ülemine kiht saadab ja vastuvõtab ainult `ControlMsg` ümbrikke ja `PeerEndpoint` aadresse, ilma et peaks tundma NAT-i, aukude avamist või andmetasandi tüüpi; kui asendab alumise kihi SSH-iga, relee või kohandatud ülekandega, jääb protokollkihi kood samaks.

Sõnumeid suunatakse vastavalt `kind` nimesaamile, `req_id` seob palvete ja vastuste; koormus toetab suvalist [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tüüpi.

## Kasutamine ja liides

```rust
////! Näitab kahe mälus asuva kontrollkanali ControlMsg'ide vahetamist ning lõpp-punktide ja koormuste kodeerimist/dekodeerimist.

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

// Noop waker: mälukanali future on alati kohe valmis
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: tühi implementatsioon vtable ei viita data määral
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Mälukanal ei pea"),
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

  // Suvaline mpath-codec tüüp on kodeeritav kontrollkanali sõnumi koormuseks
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

`ControlMsg { kind, req_id, payload }` on ainus liini ümbris. Kodeeritud kujul: `[u16 kind | u32 req_id | varint pikkus | payload]`, koormuse piir `MAX_MSG_PAYLOAD` (64 KiB); piiri ületamisel tagastatakse viga.

`new(kind, req_id, payload)` loob sõnumi; `in_namespace(&RangeInclusive<u16>)` kontrollib, kas `kind` jääb määratud nimesaama.

### Nimesaamad

| Konstant        | Intervall       | Kasutusala                                                              |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Istungiläbirääkimine ja mitmefaatse metaandmete läbirääkimine           |
| `NS_PUNCH`      | 0x0100..=0x01FF | Aukude avamise seadistuste vahetus ja samaaegse avamise koordineerimine |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Koonilise NAT-i mitme portide aukude avamine                            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Sümmeetrilise NAT-i sammuga ennustamine ja portide skannimine           |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP samaaegne avamine                                                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Rakenduse kohandatud laiendus                                           |

### `PeerEndpoint` ja `EndpointKind`

`EndpointKind` on `Direct`, `Relay`, `Ssh` või `Custom(u8)`, mis tähistab kontrollkanali käivitavat alusvõrku. `PeerEndpoint { kind, addr }` salvestab opaatse aadressibaidid; `new(kind, addr)`, `direct`, `relay`, `ssh` on loomiseks; aadressi piir `MAX_ENDPOINT_LEN` (1024 baiti).

### `ControlChannel`

Loodud kontrollkanal peab implementerima vaid nelja asünkroonset meetodit:

- `remote_endpoint()`: vastasel poole aadress.
- `send(&ControlMsg)`: edastab ühe sõnumi.
- `recv()`: vastuvõtab järgmise sõnumi, tagastab kanali sulgemisel `Closed`.
- `close()`: sulgeb kanali.

Tagastatud future'il ei ole `Send` piirangut; iga tuuma oma lõnga mudelit saab kasutada otse.

### Koormuse kodeerimine ja dekodeerimine

- `encode_payload_vec(value)`: kodeerib otse kummal, vältides ajutist puhvrit.
- `decode_payload::<T>(payload)`: dekodeerib kogu koormuse, keeldub järgnevatest baitidest.

### Vead

`Error` hõlmab kodeerimis/dekodeerimise viga `Codec`, I/O viga `Io`, kohandatud viga `Custom`, kanali sulgemise `Closed`, pikkuse piiri ületamise `TooLarge`, sõnumi tüübi mittevastavuse `UnexpectedKind { expected, got }` ja aja lõppemise `Timeout`.
