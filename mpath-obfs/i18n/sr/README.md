# Zamagljivanje paketa i demultipleksacija zasnovane na `ihash`-u

`mpath-obfs` pruža lako zamagljivanje protoka, proveru integriteta oznaka i rutiranje sesija u `O(1)` vremenu na zajedničkim portovima za višestruke putanje; u kombinaciji sa [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) može neposredno da obavija bilo koji asinhroni link bez kopiranja podataka.

Protokol nudi dva fiksna formata zaglavlja paketa: mod zamagljivanja protoka `ihash` ima 20 bajtova (`wire_sid(8) | nonce(8) | tag(4)`), dok AEAD modovi (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) imaju 32 bajta (uz dodatnu 16-bajtovu autentičacionu oznaku); oba podržavaju demultipleksaciju sesija u `O(1)` vremenu na zajedničkim fiksnim portovima.

## Poređenje performansi

${ ./bench/overview.md }

## Korišćenje i interfejsi

```rust
//! Demonstrira pakovanje na mestu pomoću `ObfsKey`, prepoznavanje sesija u `O(1)` vremenu i dekodiranje na mestu.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Zamagljuje tekst u očitom obliku na mestu i u prvih 20 bajtova upisuje zaglavlje sa zamagljivanjem i kontrolnu oznaku.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Množilac zajedničkog porta može da izvuče identifikator sesije u `O(1)` vremenu bez održavanja celokupnog stanja sesije.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Proverava kontrolnu oznaku i na mestu obnavlja sečenje teksta u očitom obliku.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Kompletan kod nalazi se u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` i format okvira

- `ObfsKey::from_uuid(uuid)`: iz 16-bajtovskog UUID-a sesije izvodi identifikator rutiranja sesije, seme oznake i so za nasumične vrednosti.
- `ObfsKey::peek_session_id(pkt)`: bez dešifrovanja korisnog opterećenja, iz 20-bajtovskog zaglavlja paketa vraća `session_id()`.
- `seal_in_place` / `seal_into`: u modu `ihash` generiše nonce različit u zavisnosti od smera, XOR tok ključa i 32-bitnu oznaku; kada je `ObfsMode` podešen na AEAD, dostupni su i `seal_aead_in_place`, `seal_aead256_in_place` i `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: proverava identifikator sesije i 32-bitnu oznaku, a zatim uklanja zamagljivanje na mestu.
- `open_in_place_table`: pored navedenih provera dodaje bit smera i tabelu za ponavljanje poruka od više pošiljalaca, što je pogodno za server koji za iste putanje roaminga u istoj sesiji koristi istu tabelu.

### Obavljač linka `ObfsLink`

Implementira osobinu `AsyncLink<B>` iz [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Slanje i primanje obavljaju se na mestu i proveravaju unutar `OwnedBuf`-a koji vraća pozivač, bez dodatnog alokiranja memorije na gomili.
- `recv_meta_bytes` direktno otpakuje podatke na mestu na `BytesMut`-u, pri čemu GRO segmenti dele isti blok primljene memorije; `try_recv_mmsg` nakon provere na mestu predaje podatke bez premestanja putem `RxMeta::head` i `buf_idx`.
- Kroz `new_aead`, `new_aead256`, `new_aead256_shared` i `new_aegis` mogu se uključiti AES-128-GCM, smerovni AES-256-GCM sa deljenim rotacionim ključem ili AEGIS-128L, uz odgovarajuće `open_aead_in_place`, `open_aead256_in_place` i `open_aegis_in_place`.
- Svi konstruktori podrazumevano uključuju proveru smerova i klizni prozor za reprodukciju od 2048 bita; tabela reprodukcije raste po potrebi počevši od 8 pošiljalaca, obuhvatajući višestruke putanje i širenje otkrivanja probijanja na serveru. `without_replay_guard` koristi se za isključivanje samo kad viši nivo već obavlja istu proveru.
- Svi konstruktori pomoću `getrandom` dodeljuju svakoj vezi nezavisan 23-bitni ID pošiljaoca, tako da sestrinske putanje iste sesije ne ponovo koriste nonce; `with_tx_ctr` prepisuje samo donjih 40 bitova sekvencnog broja paketa, a po iscrpljivanju vraća `mpath_link::Error::NonceExhausted`.
- Transparentno prosleđuje `send_many` osnovne veze i mogućnost grupnog slanja Linux GSO-a.

## Detalji procene performansi

${ ./bench/detail.md }
