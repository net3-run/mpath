# Confuzia datagramelor și demultiplexarea pe baza `ihash`

`mpath-obfs` oferă confuzie ușoară a fluxului pentru transmisia multi-cale, verificare a integrității etichetelor și rutarea sesiunilor `O(1)` pe porturi partajate; în combinație cu [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), poate încapsula direct orice legătură asincronă fără copiere de date.

Protocolul oferă două tipuri fixe de antet: modul de confuzie a fluxului `ihash` are 20 de octeți (`wire_sid(8) | nonce(8) | tag(4)`), iar modul AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) are 32 de octeți (transportând suplimentar o etichetă de autentificare de 16 octeți); ambele suportă demultiplexarea sesiunilor `O(1)` pe porturi fixe partajate.

## Comparație de performanță

${ ./bench/overview.md }

## Utilizare și interfețe

```rust
//! Demonstrație de încapsulare pe loc a `ObfsKey`, identificare a sesiunii `O(1)` și decapsulare pe loc.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Confuzie pe loc a textului clar și scriere în primii 20 de octeți a antetului de confuzie și a etichetei de verificare
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Multiplexorul de porturi partajate poate extrage identificatorul sesiunii în `O(1)` fără a deține starea completă a sesiunii
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verificarea etichetei și restaurarea pe loc a secvenței de text clar
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Codul complet este disponibil la [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` și formatul cadrelor

- `ObfsKey::from_uuid(uuid)`: derivă ID-ul de rutare a sesiunii, sămânța etichetei și sarea pentru nonce dintr-un UUID de sesiune de 16 octeți.
- `ObfsKey::peek_session_id(pkt)`: recuperează `session_id()` din antetul de 20 de octeți fără a decripta încărcătura utilă.
- `seal_in_place` / `seal_into`: în modul `ihash`, generează un nonce specific direcției, un flux de chei XOR și o etichetă de 32 de biți; când `ObfsMode` activează AEAD, oferă suplimentar `seal_aead_in_place`, `seal_aead256_in_place` și `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verifică ID-ul sesiunii și eticheta de 32 de biți, apoi desfăce confuzia pe loc.
- `open_in_place_table`: adaugă verificărilor de mai sus bitul de direcție și o tabelă de retransmitere pentru mai mulți expeditori, fiind potrivită pentru ca serverul să reutilizeze o singură tabelă pentru căile de roaming ale aceleiași sesiuni.

### Încapsulator de legături `ObfsLink`

Implementează caracteristica `AsyncLink<B>` din [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Procesele de trimitere și primire se realizează pe loc în `OwnedBuf` returnat de apelant, fără a aloca buffer-e suplimentare pe heap.
- `recv_meta_bytes` decapsulează direct pe loc în `BytesMut`, iar segmentele GRO partajează aceeași memorie de recepție; `try_recv_mmsg` validează pe loc și livrează fără copiere prin `RxMeta::head` și `buf_idx`.
- Prin `new_aead`, `new_aead256`, `new_aead256_shared` și `new_aegis` se pot activa AES-128-GCM, AES-256-GCM direcțional cu chei partajate rotative sau AEGIS-128L, oferind corespunzător `open_aead_in_place`, `open_aead256_in_place` și `open_aegis_in_place`.
- Toți constructorii activează implicit verificarea direcției și o fereastră glisantă de retransmitere de 2048 de biți; tabela de retransmitere se extinde la cerere începând de la 8 expeditori, acoperind fan-out-ul serverului pentru multi-cale și detectarea perforării tunelurilor. `without_replay_guard` se folosește pentru dezactivare doar dacă nivelul superior a efectuat deja o verificare echivalentă.
- Toți constructorii alocă prin `getrandom` un ID de expeditor unic de 23 de biți pentru fiecare legătură, astfel încât căile surori ale aceleiași sesiuni să nu reutilizeze nonce-ul; `with_tx_ctr` suprascrie doar cei 40 de biți inferiori ai secvenței de pachete și, la epuizare, returnează `mpath_link::Error::NonceExhausted`.
- Transmite transparent capacitățile de trimitere în lot `send_many` și GSO de la Linux ale legăturii subiacente.

## Detalii privind evaluarea performanței

${ ./bench/detail.md }
