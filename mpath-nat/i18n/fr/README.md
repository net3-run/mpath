# Classification des comportements NAT et codage/décodage STUN

`mpath-nat` est une bibliothèque de détection NAT sans I/O : elle classe les adresses de mappage obtenues par sondage STUN en 9 types de comportements NAT, et détermine, selon le décalage de port, si un NAT symétrique est prévisible et si un trou de percée directe est possible.

Le même crate fournit également le codage/décodage des paquets de liaison STUN (RFC 5389), l'analyse des paquets de mappage de port NAT-PMP et PCP, ainsi que des calculs EWMA et de délai de compensation réutilisables pour les sondages concurrents.

## Utilisation et interface

```rust
//! Démo du codage/décodage des paquets de liaison STUN et de la classification des comportements NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Codage de la requête puis relecture pour vérifier la cohérence du FINGERPRINT et des champs
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Construction et décodage d'une réponse portant une adresse de mappage
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // Détermination du comportement NAT à partir des observations : mappage inchangé et aucune réponse de changement d'IP/port reçue
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Code complet dans [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Énumération à 9 valeurs, alignée sur la RFC 5780 et les NAT symétriques à pas prévisible :

- `OpenInternet` : l'adresse publique locale est identique à l'adresse de mappage.
- `NoPat` : IP publique, mais le port est réécrit en 1:1.
- `FullCone`, `Restricted`, `PortRestricted` : NAT de type cône à mappage indépendant de l'extrémité, differingant par les conditions de filtrage entrant.
- `Symmetric` : le port de mappage varie avec l'adresse de destination ; le décalage est imprévisible.
- `SymUdpFirewall` : ne laisse passer que les destinations ayant un historique de sortie ; le mappage ne varie pas avec la destination.
- `SymmetricEasyInc`, `SymmetricEasyDec` : le port évolue par pas fixe positif ou négatif, prévisible et exploitable pour le port spraying.

Aides à la détermination : `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Sérialisation via `as_u8` / `from_u8`, implémentation de `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` reçoit l'ensemble des observations brutes d'un sondage :

- `local_addr` : adresse de liaison locale.
- `mapped_primary` : adresse externe rapportée par l'extrémité STUN principale.
- `mapped_other` : mappage obtenu en interrogeant une seconde extrémité STUN depuis le même socket local.
- `mapped_stun_li` : liste de mappages STUN indépendants enregistrés dans l'ordre des requêtes.
- `recv_change_ip_port`, `recv_change_port` : indique si les réponses de changement d'IP ou de port (RFC 5780) ont été reçues.
- `port_sample_li` : ports de mappage obtenus lors de

`NatClassifier::classify(&input)` renvoie `NatReport { nat, mapped, stride }`. `stride` correspond au pas de port déduit ; il vaut 0 si la déduction est impossible.

### Paquets STUN

`StunReq` représente un Binding Request, avec les champs `tx_id` (12 octets), `change_ip`, `change_port` et `add_fingerprint`. `encode_to(&mut buf)` écrit le paquet et renvoie sa longueur ; `decode_from(pkt)` valide le magic cookie et le FINGERPRINT. `StunResp` porte deux points finaux optionnels, `mapped` et `other`, et partage les mêmes interfaces de codage/décodage.

### Mappage de ports

- `MapRequest` + `MapProtocol` : `encode_natpmp` génère une requête NAT-PMP, `encode_pcp` génère une requête PCP.
- `decode_natpmp_map` / `decode_pcp_map` : analyse la réponse et renvoie un `MapLease` ou un `PcpMapResponse`.
- `renew_after_sec` : indique le délai de renouvellement en fonction de la durée du bail.

### Estimation de latence

`EwmaRtt` agrège les échantillons réussis via `record_ok(rtt_us)` (alpha = 1/4), `record_fail(now_ns)` déclenche un backoff exponentiel et entre en refroidissement, `in_cooldown` vérifie si le refroidissement est toujours actif.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` calcule le p75 du RTT multiplié par 1,5, borne la valeur dans l'intervalle donné et l'utilise comme délai de couverture pour les requêtes concurrentes ; en l'absence d'échantillon, renvoie `fallback`.

### Crates associés

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) : lecture/écriture binaires et `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) : sélectionne la stratégie de percée en fonction du résultat de classification.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) : simule une passerelle NAT à 9 états.
