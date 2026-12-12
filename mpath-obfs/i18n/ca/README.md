# Ofuscació i desmultiplexió de paquets basada en `ihash`

`mpath-obfs` ofereix ofuscació lleugera de fluxos, verificació d'integritat d'etiquetes i encaminament de sessions `O(1)` en ports compartits per a la transmissió multiparcial; combinat amb [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), pot encapsular directament qualsevol enllaç asíncron sense còpies.

El protocol ofereix dos tipus de caps fixes: el mode d'ofuscació de flux `ihash` té 20 bytes (`wire_sid(8) | nonce(8) | tag(4)`), mentre que el mode AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) té 32 bytes (incloent-hi una etiqueta d'autenticació addicional de 16 bytes); tots dos admeten la desmultiplexió de sessions `O(1)` en ports fixes compartits.

## Comparativa de rendiment

${ ./bench/overview.md }

## Ús i interfícies

```rust
//! Demostració de l'empaquetament in situ amb `ObfsKey`, la identificació de sessions `O(1)` i el desempaquetament in situ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Ofusca in situ el text en clar i escriu el cap d'ofuscació i l'etiqueta de verificació en els primers 20 bytes
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // El multiplexor de ports compartits pot extreure l'identificador de sessió en O(1) sense mantenir l'estat complet de la sessió
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifica l'etiqueta i restaura in situ el fragment de text en clar
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

El codi complet es troba a [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` i format de les trames

- `ObfsKey::from_uuid(uuid)`: deriva l'ID d'encaminament de la sessió, la llavor de l'etiqueta i la sal del nombre aleatori a partir d'un UUID de sessió de 16 bytes.
- `ObfsKey::peek_session_id(pkt)`: recupera `session_id()` a partir del cap de 20 bytes sense desxifrar la càrrega útil.
- `seal_in_place` / `seal_into`: en el mode `ihash`, genera un nonce diferenciat per direcció, un flux de claus XOR i una etiqueta de 32 bits; quan `ObfsMode` activa AEAD, també proporciona `seal_aead_in_place`, `seal_aead256_in_place` i `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verifica l'ID de sessió i l'etiqueta de 32 bits, i desofusca in situ.
- `open_in_place_table`: afegeix a la verificació anterior un bit de direcció i una taula de repetició per a múltiples emissors; és adequat perquè el servidor reutilitzi una única taula per a les rutes de roaming d'una mateixa sessió.

### Encapsulador d'enllaç `ObfsLink`

Implementa la característica `AsyncLink<B>` de [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Els processos d'enviament i recepció es processen i verifiquen in situ dins d'un `OwnedBuf` retornat pel cridant, sense assignar bufers addicionals a l'heap.
- `recv_meta_bytes` desempaqueta directament in situ sobre un `BytesMut`; els fragments GRO comparteixen el mateix bloc de memòria de recepció; `try_recv_mmsg` verifica in situ i, mitjançant `RxMeta::head` i `buf_idx`, lliura les dades sense cap moviment de memòria.
- Mitjançant `new_aead`, `new_aead256`, `new_aead256_shared` i `new_aegis` es poden activar AES-128-GCM, AES-256-GCM direccional amb clau rotatòria compartida o AEGIS-128L, i es proporcionen en conseqüència `open_aead_in_place`, `open_aead256_in_place` i `open_aegis_in_place`.
- Tots els constructors activen per defecte la verificació de direcció i una finestra de reintent lliscant de 2048 bits; la taula de reintent creix segons cal a partir de 8 emissors, cobrint el ventall de camins múltiples i deteccions de perforació del servidor. Només s'ha de desactivar amb `without_replay_guard` quan la capa superior ja ha efectuat una verificació equivalent.
- Tots els constructors assignen, mitjançant `getrandom`, un identificador d'emissor independent de 23 bits a cada enllaç, de manera que els camins germans d'una mateixa sessió no reutilitzen el nonce; `with_tx_ctr` només sobrescriu els 40 bits inferiors del número de paquet i, quan s'esgota, retorna `mpath_link::Error::NonceExhausted`.
- Transmet transparentment les capacitats d'enviament en lots `send_many` de l'enllaç subjacent i de Linux GSO.

## Detalls de l'avaluació de rendiment

${ ./bench/detail.md }
