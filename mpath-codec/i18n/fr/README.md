# Encodage/décodage binaire léger

`mpath-codec` fournit aux protocoles de transport des primitives d'encodage/décodage en grand-boutiste, écrites à la main : entiers à longueur fixe, entiers à longueur variable LEB128 canoniques, entiers à longueur variable avec préfixe deux bits de QUIC (RFC 9000), et un `Reader` admettant les tranches en copie nulle.

Les types personnalisés s'intègrent via les traits `Encode` / `Decode`, sans dépendre d'un framework de sérialisation ni d'allocations de tampons intermédiaires.

## Utilisation et interface

```rust
//! Démo de l'encodage/décodage aller-retour Writer/Reader et des entiers à longueur variable QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Écriture d'un entier à longueur variable LEB128 canonique et de chaînes
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Relecture en copie nulle depuis le même tampon
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Entier à longueur variable avec préfixe deux bits QUIC (RFC 9000)
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` et `Decode`

`Encode::encode(&self, w: &mut Writer)` écrit dans le tampon de l'appelant ; `Decode::decode(&mut Reader)` lit depuis une tranche.

Implémenté pour les entiers à longueur fixe, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` et les paires. Les chaînes d'octets et les chaînes de caractères sont préfixées d'une longueur LEB128 ; `Option` est marqué par `0` / `1` ; les entiers sont systématiquement en grand-boutiste.

`decode_exact` décode la tranche entière et rejette les octets superflus. Avec la fonctionnalité `bytes` activée, `Bytes` est également pris en charge.

### `Writer` et `Reader`

`Writer::new(&mut [u8])` écrit dans un tampon fixe ; un dépassement de bord renvoie `BufferFull` ; `position` / `rewind` permettent de réécrire en arrière, `fill_u32_be` complète une longueur dans un emplacement réservé. `finish` renvoie la tranche écrite.

`Reader::new(&[u8])` lit en copie nulle. `take(n)` renvoie une tranche empruntée, `take_rest` récupère le reste, `array::<N>()` copie un tableau de longueur fixe, `skip` avance. `position` / `remaining` / `is_empty` servent au contrôle des bornes.

### Entiers à longueur variable

`varint::encoded_len` calcule le nombre d'octets LEB128 ; `Writer::varint` et `Reader::varint` assurent l'écriture et la lecture, le décodage rejetant tout encodage non minimal.

`varint::encode_quic` / `decode_quic` traitent le format à préfixe de longueur deux bits de la RFC 9000 ; `quic_len` renvoie le nombre d'octets requis (1, 2, 4 ou 8) ; `QUIC_MAX` est la valeur maximale.

### Fonctions utilitaires

- `encode_vec` / `decode_vec` : encodage/décodage de vecteurs préfixés sans limite de taille ; la capacité de décodage est contrainte par le nombre d'octets restants.
- `encode_slice` / `decode_vec_bounded` : pour les cas exigeant une limite explicite ; le décodage est simultanément contrainte par `max_len` et les octets restants.
- `encode_to_vec` : écrit dans un tampon nouvellement alloué, en doublant automatiquement en cas de `BufferFull`.
- `encode_u32_framed` : écrit en une passe `[longueur u32_be | charge utile]`.
- `encode_vec_uninit` : écrit directement sur la capacité non initialisée, évitant la mise à zéro.
