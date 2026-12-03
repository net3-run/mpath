# Irrotetut ohjaustason viestit

Määritetään ohjaustason käynnistyksen ja signalointikanavien abstraktiot. Yläkerros vain lähettää ja vastaanottaa `ControlMsg`-kuoria ja `PeerEndpoint`-osoitteita, eikä sen tarvitse tuntea NAT:ia, rei'itystä tai datatason tyyppejä; kun taustakerros vaihdetaan SSH:hen, välitykseen tai mukautettuun siirtoon, protokollakerroksen koodi pysyy muuttumattomana.

Viestit reititetään sen nimiavaruuden mukaan, johon `kind` kuuluu, ja `req_id`:llä yhdistetään pyyntö ja vastaus; hyötykuorma voi sisältää minkä tahansa [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-tyypin.

## Käyttö ja rajapinta

```rust
//! Esittelee kahden muistissa toimivan ohjauskanavan välisen ControlMsg-vaihdon sekä päätepisteiden ja hyötykuorman koodauksen/dekoodauksen.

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

// No-op-waker: muistikanavan future on aina heti valmis
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: tyhjän toteutuksen vtable ei dereferensoi data-osoittimen
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("muistikanava ei koskaan jää odottamaan"),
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

  // Mikä tahansa mpath-codec-tyyppi voidaan koodata ohjausviestin hyötykuormaksi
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

`ControlMsg { kind, req_id, payload }` on ainoa siirrettävä kirjekuori. Se koodataan muotoon `[u16 kind | u32 req_id | varint pituus | payload]`; hyötykuorman yläraja on `MAX_MSG_PAYLOAD` (64 KiB), ja rajan ylityksestä palautetaan virhe.

`new(kind, req_id, payload)` muodostaa viestin; `in_namespace(&RangeInclusive<u16>)` tarkistaa, kuuluuko `kind` annettuun nimiavaruuteen.

### Nimiavaruudet

| Vakio           | Väli            | Käyttötarkoitus                                                 |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Istunnon kättely ja monipolun metatietojen neuvottelu           |
| `NS_PUNCH`      | 0x0100..=0x01FF | Rei'itysasetusten vaihto ja samanaikaisen avauksen koordinointi |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Kartiomaisen NAT:n moniporttinen rei'itys                       |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Symmetrisen NAT:n porttiaskeleiden ennakointi ja porttiskannaus |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP:n samanaikainen avaus                                       |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Sovelluksen mukautetut laajennukset                             |

### `PeerEndpoint` ja `EndpointKind`

`EndpointKind` on `Direct`, `Relay`, `Ssh` tai `Custom(u8)`, ja se ilmaisee ohjauskanavan käynnistävän taustaverkon. `PeerEndpoint { kind, addr }` tallentaa läpinäkymättömät osoitetavut; rakentamiseen käytetään funktioita `new(kind, addr)`, `direct`, `relay`, `ssh`; osoitteen yläraja on `MAX_ENDPOINT_LEN` (1024 tavua).

### `ControlChannel`

Jo muodostetun ohjauskanavan tarvitsee toteuttaa vain neljä asynkronista metodia:

- `remote_endpoint()`: vastapuolen osoite.
- `send(&ControlMsg)`: lähettää yhden viestin.
- `recv()`: vastaanottaa seuraavan viestin; palauttaa `Closed`, kun kanava suljetaan.
- `close()`: sulkee kanavan.

Palautetulla futurella ei ole `Send`-rajoitetta, joten yksi säie per ydin -malli voi käyttää sitä suoraan.

### Hyötykuorman koodaus ja dekoodaus

- `encode_payload_vec(value)`: koodaa suoraan kekoon ilman väliaikaista puskuria.
- `decode_payload::<T>(payload)`: dekoodaa koko hyötykuorman ja hylkää perässä tulevat tavut.

### Virheet

`Error` kattaa koodaus- ja dekoodausvirheen `Codec`, I/O-virheen `Io`, mukautetun virheen `Custom`, kanavan sulkeutumisen `Closed`, pituuden ylityksen `TooLarge`, viestityypin poikkeaman `UnexpectedKind { expected, got }` ja aikakatkaisun `Timeout`.
