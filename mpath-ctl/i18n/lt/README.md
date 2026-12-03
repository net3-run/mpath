# Atsietos valdymo plokštumos žinutės

Apibrėžiamos valdymo plokštumos paleidimo ir signalizacijos kanalų abstrakcijos. Viršutiniai sluoksniai tik siunčia ir gauna `ControlMsg` vokus bei `PeerEndpoint` adresus, jiems nereikia žinoti apie NAT, skylų pramušimą ar duomenų plokštumos tipą; pakeitus apatinį sluoksnį į SSH, retransliatorių ar pasirinktinį transportą, protokolo sluoksnio kodas lieka nepakitęs.

Žinutės nukreipiamos pagal vardų erdvę, kuriai priklauso `kind`, o užklausos ir atsakymai susiejami naudojant `req_id`; naudingojoje apkrovoje galima perduoti bet kokio [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) tipo reikšmę.

## Naudojimas ir sąsajos

```rust
//! Demonstruojamas dviejų valdymo kanalų atmintyje apsikeitimas ControlMsg bei galinių taškų ir naudingosios apkrovos kodavimas ir dekodavimas.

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

// Nieko nedarantis waker: atminties kanalo future visada iš karto parengtas
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: tuščio įgyvendinimo vtable niekada nedereferencuoja data rodyklės
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("atminties kanalas niekada nepereina į laukimo būseną"),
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

  // Bet koks mpath-codec tipas gali būti užkoduotas kaip valdymo žinutės naudingoji apkrova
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

`ControlMsg { kind, req_id, payload }` yra vienintelis tinklo vokas. Koduojamas kaip `[u16 kind | u32 req_id | varint ilgis | payload]`, maksimalus naudingosios apkrovos dydis yra `MAX_MSG_PAYLOAD` (64 KiB), viršijus limitą grąžinama klaida.

`new(kind, req_id, payload)` sukuria žinutę; `in_namespace(&RangeInclusive<u16>)` nustato, ar `kind` patenka į nurodytą vardų erdvę.

### Vardų erdvės

| Konstanta       | Intervalas      | Paskirtis                                                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Sesijos inicijavimas ir daugiakelių metaduomenų derinimas                        |
| `NS_PUNCH`      | 0x0100..=0x01FF | Apsikeitimas skylų pramušimo konfigūracija ir vienu metu atidarymo koordinavimas |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Kūginio NAT skylų pramušimas per kelis prievadus                                 |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Simetrinio NAT žingsnio prognozavimas ir prievadų skenavimas                     |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP vienu metu atidarymas                                                        |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Pasirinktiniai programos plėtiniai                                               |

### `PeerEndpoint` ir `EndpointKind`

`EndpointKind` gali būti `Direct`, `Relay`, `Ssh` arba `Custom(u8)` ir nurodo apatinį tinklą, kuriuo paleidžiamas valdymo kanalas. `PeerEndpoint { kind, addr }` saugo nepermatomus adreso baitus; konstruoti naudojami `new(kind, addr)`, `direct`, `relay`, `ssh`; maksimalus adreso ilgis yra `MAX_ENDPOINT_LEN` (1024 baitai).

### `ControlChannel`

Užmegztam valdymo kanalui tereikia įgyvendinti keturis asinchroninius metodus:

- `remote_endpoint()`: nuotolinio partnerio adresas.
- `send(&ControlMsg)`: siunčia vieną žinutę.
- `recv()`: gauna kitą žinutę; kai kanalas uždaromas, grąžina `Closed`.
- `close()`: uždaro kanalą.

Grąžinami future neturi `Send` apribojimo, todėl juos galima tiesiogiai naudoti gijos vienam branduoliui modelyje.

### Naudingosios apkrovos kodavimas ir dekodavimas

- `encode_payload_vec(value)`: koduoja tiesiogiai dinaminėje atmintyje, be laikinų buferių.
- `decode_payload::<T>(payload)`: dekoduoja visą naudingąją apkrovą, atmesdamas likusius baitus.

### Klaidos

`Error` apima kodavimo ir dekodavimo klaidas `Codec`, I/O klaidas `Io`, pasirinktines klaidas `Custom`, kanalo uždarymą `Closed`, ilgio viršijimą `TooLarge`, žinutės tipo neatitikimą `UnexpectedKind { expected, got }` ir laiko limito viršijimą `Timeout`.
