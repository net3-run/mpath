# Coordination du NAT punching indépendante du temps d'exécution

`mpath-punch` est chargé d'établir la connexion entre les deux chemins après le NAT : il échange les types de NAT et les adresses candidates des deux côtés, choisit une stratégie de connexion directe, de type cône, symétrique ou relais, puis, une fois la détection réussie, fournit la liaison directement utilisable par la session. Lorsque UDP n'est pas disponible, il peut également passer à TCP pour une ouverture simultanée.

Le crate lui-même n'interagit ni avec les sockets ni avec l'horloge ; toutes les E/S sont effectuées via `PunchHost` et toutes les signaux sont injectés via `PunchSignal`. Ainsi, la même stratégie peut s'exécuter sur le temps d'exécution `hio` réel de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), comme dans l'émulateur déterministe [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Utilisation et interfaces

```rust
//! Démonstration de la sélection d'une stratégie de punching en fonction des types de NAT des deux côtés, ainsi que de la vérification des paquets de détection.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Pour un NAT cône face à un NAT symétrique prévisible, utiliser la prédiction du port côté symétrique.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Le paquet de détection est fixe à 32 octets, avec un magic et une vérification CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Le pair répond avec son propre nonce via un Pong.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Le code complet est disponible dans [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Sélection de la stratégie

`select_punch_method(local, remote)` réduit les `NatType` des deux côtés en `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), puis consulte une table de décision pour obtenir un `PunchMethod` :

- `Direct` : les deux côtés sont sur le réseau public, connexion directe.
- `Cone` : l'un des côtés est de type ouvert ou les deux sont de type cône.
- `SymToCone` : combinaison d'un cône et d'un symétrique.
- `BothEasySym` : les deux côtés sont des NAT symétriques à pas prévisible.
- `TcpSimOpen` : l'appelant choisit séparément un `TcpPuncher` lorsque le chemin UDP n'est pas disponible ; la table de décision ne le renvoie pas.
- `RelayOnly` : l'un des côtés est inconnu ou fortement symétrique, seule la liaison par relais est possible.

### `PunchProfile` et adresses candidates

`PunchProfile` contient le `nat`, le pas de prédiction `stride`, un `nonce` servant à arbitrer les conflits, ainsi que jusqu'à `MAX_CANDIDATE_CNT` `Candidate`. Un `Candidate` est composé d'une `LinkAddr`, d'une priorité et d'un indicateur d'adresse réfléchie. Il implémente `Encode` / `Decode` et peut être directement inséré dans la charge utile d'un message de contrôle.

### `PunchPacket`

Le paquet de détection fixe de 32 octets contient, après le magic et la version, successivement `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, suivi de 4 octets pour la CRC32.

- `ping(session_token, sender_nonce, seq)` génère un paquet de détection.
- `pong(local_nonce)` génère une réponse.
- `encode_to(buf)` écrit les données et renvoie la longueur.
- `decode_verify(pkt)` vérifie la longueur, le magic, la version et la CRC32.

### `PunchCoordinator`

Processus complet de coordination d'une opération de punching :

- `negotiate(signal, local, req_id)` échange les `PunchProfile`, détermine le `GlareRole` en fonction de la valeur des `nonce`, puis renvoie le profile distant, la méthode sélectionnée et le rôle.
- `run_strategy(peer_key, role, ctx, strategy)` exécute la stratégie sous la protection des mécanismes de backoff, de liste noire et de verrou d'exclusion mutuelle pour le punching symétrique, et renvoie un `Vec<PunchedPath>`.

`resolve_glare` déclenche de manière déterministe l'arbitrage simultané. `PunchBackoff` applique un backoff exponentiel en fonction du nombre d'échecs, `PunchBlacklist` bloque temporairement le pair après des échecs consécutifs, et `SymPunchLock` garantit qu'un seul punching symétrique lourd s'exécute à chaque instant.

### Stratégies intégrées

- `ConePuncher` : après échange des adresses candidates, envoie des paquets de détection dans les deux sens ; convient aux NAT de type cône.
- `SymPuncher` : `sym_to_cone()` est utilisé pour un cône face à un symétrique, et `both_easy_sym()` pour deux NAT symétriques prévisibles ; il utilise en interne `PortSpray` pour effectuer une dispersion sur les ports prédits.
- `TcpPuncher` : réutilise le même port local pour une ouverture TCP simultanée et vérifie la connexion.

Toutes implémentent `PunchStrategy` et fournissent `method`, `signal_range`, `initiate` et `respond`, appelés par `PunchCoordinator`.

### `PunchHost` et `PunchSignal`

`PunchHost` abstrait les E/S et l'horloge : allocation/libération de tampons, liaison UDP, liaison d'un pool de ports, ouverture TCP simultanée, mise en veille, heure actuelle, adresse réfléchie et réglage du TTL. Les implémentations réelles se trouvent dans `HioPunchHost` et `ObfsPunchHost` de `mpath-hio`, tandis que l'implémentation simulée est `SimPunchHost`.

`PunchSignal` exige uniquement l'envoi et la réception de `ControlMsg`. `CtlPunchSignal` peut adapter n'importe quel `mpath_ctl::ControlChannel` en canal de signalisation.

### Crates associés

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat) : types de NAT et pas de prédiction.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) : messages de contrôle et canaux de signalisation.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) : abstractions de liaison et d'adresse.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) : Hôte socket réel.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) : Hôte déterministe et simulation NAT.
