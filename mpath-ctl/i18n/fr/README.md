# Messages de plan de contrôle découplés

Définit l'abstraction du démarrage du plan de contrôle et du canal de signalisation. La couche supérieure ne manipule que les enveloppes `ControlMsg` et les adresses `PeerEndpoint`, sans connaître les détails du NAT, de la perforation ou du type de plan de données ; lorsque la couche inférieure est remplacée par SSH, relais ou un transport personnalisé, le code de la couche de protocole reste inchangé.

Les messages sont routés selon l'espace de noms auquel appartient `kind`, et `req_id` associe les requêtes aux réponses ; la charge utile peut porter n'importe quel type [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## Utilisation et interface

```rust
//! Démonstration de l'échange de ControlMsg entre deux canaux de contrôle en mémoire, avec encodage/décodage des endpoints et des charges utiles.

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

// Waker inerte : les futures des canaux en mémoire sont toujours immédiatement prêts
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY : la table de vtable de l'implémentation vide ne déréférence pas le pointeur data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Les canaux en mémoire ne se suspendent pas"),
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

  // Tout type mpath-codec peut être encodé comme charge utile de message de contrôle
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

`ControlMsg { kind, req_id, payload }` est l'unique enveloppe sur le fil. L'encodage est `[u16 kind | u32 req_id | varint longueur | payload]`, avec une charge utile maximale de `MAX_MSG_PAYLOAD` (64 Ko) ; en cas de dépassement, une erreur est retournée.

`new(kind, req_id, payload)` construit le message ; `in_namespace(&RangeInclusive<u16>)` vérifie si `kind` appartient à l'espace de noms spécifié.

### Espaces de noms

| Constante       | Intervalle      | Utilisation                                                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Poignée de main de session et négociation des métadonnées multipath            |
| `NS_PUNCH`      | 0x0100..=0x01FF | Échange de configuration de perforation et coordination d'ouverture simultanée |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Perforation multiports NAT conique                                             |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Prévision par pas et balayage de ports NAT symétrique                          |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Ouverture simultanée TCP                                                       |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extensions personnalisées de l'application                                     |

### `PeerEndpoint` et `EndpointKind`

`EndpointKind` prend la valeur `Direct`, `Relay`, `Ssh` ou `Custom(u8)`, représentant le réseau sous-jacent pour le démarrage du canal de contrôle. `PeerEndpoint { kind, addr }` stocke des octets d'adresse opaques ; `new(kind, addr)`, `direct`, `relay`, `ssh` servent à la construction ; l'adresse est limitée à `MAX_ENDPOINT_LEN` (1024 octets).

### `ControlChannel`

Un canal de contrôle établi n'a besoin que de quatre méthodes asynchrones :

- `remote_endpoint()` : adresse de l'extrémité distante.
- `send(&ControlMsg)` : envoyer un message.
- `recv()` : recevoir le message suivant ; renvoie `Closed` lorsque le canal est fermé.
- `close()` : fermer le canal.

Les futures retournées ne sont pas contraintes par `Send` ; le modèle thread-per-core peut les utiliser directement.

### Encodage/décodage de la charge utile

- `encode_payload_vec(value)` : encodage directement dans le tas, sans tampon intermédiaire.
- `decode_payload::<T>(payload)` : décode la charge utile complète, rejetant tout octet excédentaire.

### Erreurs

`Error` couvre les erreurs d'encodage/décodage `Codec`, les erreurs E/S `Io`, les erreurs personnalisées `Custom`, la fermeture de canal `Closed`, le dépassement de longueur `TooLarge`, le type de message inattendu `UnexpectedKind { expected, got }` et le dépassement de délai `Timeout`.
