# Obscurcissement et démultiplexage de paquets basés sur `ihash`

`mpath-obfs` fournit un obscurcissement de flux léger, une vérification d'intégrité des étiquettes et un routage de session `O(1)` sur port partagé pour les transmissions multipath. Associé à [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), il peut encapsuler directement n'importe quel lien asynchrone sans copie.

Le protocole propose deux en-têtes de paquet fixes : le mode d'obscurcissement de flux `ihash` utilise 20 octets (`wire_sid(8) | nonce(8) | tag(4)`), le mode AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) en utilise 32 (avec une étiquette d'authentification supplémentaire de 16 octets), les deux prenant en charge le démultiplexage de session `O(1)` sur port partagé fixe.

## Comparaison des performances

${ ./bench/overview.md }

## Utilisation et interfaces

```rust
//! Démonstration de l'encapsulation in-place avec `ObfsKey`, de l'identification de session `O(1)` et du dépaquetage in-place.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Obscurcit le texte clair in-place et écrit l'en-tête d'obscurcissement ainsi que l'étiquette de vérification dans les 20 premiers octets.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Le multiplexeur de port partagé peut extraire l'identifiant de session en `O(1)` sans conserver l'état complet de la session.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Vérifie l'étiquette et restaure le texte clair in-place.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Le code complet est disponible dans [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` et format des trames

- `ObfsKey::from_uuid(uuid)` : dérive l'ID de routage de session, la graine d'étiquette et le sel de nonce à partir d'un UUID de session de 16 octets.
- `ObfsKey::peek_session_id(pkt)` : récupère le `session_id()` à partir de l'en-tête de 20 octets sans déchiffrer la charge utile.
- `seal_in_place` / `seal_into` : en mode `ihash`, génère un nonce distinguant la direction, un flux de clés XOR et une étiquette de 32 bits ; lorsque `ObfsMode` active AEAD, fournit également `seal_aead_in_place`, `seal_aead256_in_place` et `seal_aegis_in_place`.
- `open_in_place` / `open_shift` : vérifie l'ID de session et l'étiquette de 32 bits, puis désobscurcit in-place.
- `open_in_place_table` : ajoute aux vérifications ci-dessus un bit de direction et une table de rejeu multi-expéditeurs, adaptée au serveur qui réutilise une seule table pour les chemins nomades d'une même session.

### Wrapper de lien `ObfsLink`

Implémente la trait `AsyncLink<B>` de [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) :

- Les opérations d'envoi et de réception sont réalisées in-place et vérifiées dans un `OwnedBuf` fourni par l'appelant, sans allocation supplémentaire sur le tas.
- `recv_meta_bytes` dépaquette directement in-place dans un `BytesMut`, les segments GRO partageant le même tampon de réception ; `try_recv_mmsg` vérifie in-place puis livre sans copie via `RxMeta::head` et `buf_idx`.
- `new_aead`, `new_aead256`, `new_aead256_shared` et `new_aegis` permettent d'activer respectivement AES-128-GCM, AES-256-GCM directionnel avec clé partagée par rotation, ou AEGIS-128L, et fournissent en conséquence `open_aead_in_place`, `open_aead256_in_place` et `open_aegis_in_place`.
- Tous les constructeurs activent par défaut la vérification de direction et une fenêtre glissante de rejeu de 2048 bits ; la table de rejeu s'agrandit à la demande à partir de 8 expéditeurs, couvrant le multipath et le fan-out de détection de traversée de pare-feu côté serveur. `without_replay_guard` ne doit être utilisé que si une vérification équivalente est déjà effectuée par la couche supérieure.
- Tous les constructeurs utilisent `getrandom` pour attribuer à chaque lien un ID d'émetteur indépendant de 23 bits, afin que les chemins frères d'une même session ne réutilisent pas le nonce ; `with_tx_ctr` ne remplace que les 40 bits de poids faible de la séquence de paquets et renvoie `mpath_link::Error::NonceExhausted` en cas d'épuisement.
- Permet la transmission transparente de `send_many` et de la capacité d'envoi par lots GSO Linux du lien sous-jacent.

## Détails de l'évaluation des performances

${ ./bench/detail.md }
