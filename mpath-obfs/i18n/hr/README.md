# Zamušavanje i demultipleksiranje paketa na temelju `ihash`

`mpath-obfs` za višestazni prijenos pruža lagano zamušavanje protoka, provjeru integriteta oznaka i `O(1)` usmjeravanje sesija na zajedničkim portovima. U kombinaciji s [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) može izravno omotati bilo koju asinkronu vezu s nultim kopiranjem.

Protokol nudi dvije fiksne vrste zaglavlja paketa: `ihash` način zamušavanja protoka zauzima 20 bajtova (`wire_sid(8) | nonce(8) | tag(4)`), a AEAD načini (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) zauzimaju 32 bajta (uz dodatnu 16-bajtovnu autentičacijsku oznaku). Oboje podržavaju `O(1)` demultipleksiranje sesija na zajedničkim fiksnim portovima.

## Usporedba performansi

${ ./bench/overview.md }

## Upotreba i sučelja

```rust
//! Demonstracija pakiranja na mjestu s `ObfsKey`, `O(1)` prepoznavanje sesije i dekodiranje na mjestu.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Zamušavanje čistog teksta na mjestu te upis 20-bajtovnog zamušavanog zaglavlja i kontrolne oznake
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Višekratni korisnik zajedničkog porta može `O(1)` izdvojiti identifikator sesije bez držanja potpunog stanja sesije
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Provjera oznake i obnavljanje reza čistog teksta na mjestu
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Cjelokupan kod nalazi se u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` i format okvira

- `ObfsKey::from_uuid(uuid)`: iz 16-bajtovnog UUID-a sesije izvodi ID usmjeravanja sesije, sjeme oznake i solt za nasumične brojeve.
- `ObfsKey::peek_session_id(pkt)`: bez dešifriranja korisnog opterećenja vraća `session_id()` iz 20-bajtovnog zaglavlja.
- `seal_in_place` / `seal_into`: u `ihash` načinu generira nonce različit po smjeru, XOR ključni tok i 32-bitnu oznaku; kada je `ObfsMode` postavljen na AEAD, dodatno su dostupni `seal_aead_in_place`, `seal_aead256_in_place` i `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: provjerava ID sesije i 32-bitnu oznaku te zamušavanje uklanja na mjestu.
- `open_in_place_table`: uz navedene provjere dodaje bit smjera i tablicu ponovljenih poruka za više pošiljatelja, prikladno za poslužiteljsku ponovnu uporabu iste tablice za putanje roaminga unutar iste sesije.

### Omotač veze `ObfsLink`

Implementira značajku `AsyncLink<B>` iz [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Slanje i primanje obavljaju se na mjestu unutar `OwnedBuf` koji vraća pozivatelj, bez dodatne alokacije međuspremnika na hrpi.
- `recv_meta_bytes` dekodira podatke izravno u `BytesMut` na mjestu, pri čemu GRO segmenti dijele istu primljenu memoriju; `try_recv_mmsg` nakon provjere na mjestu predaje podatke bez premještanja putem `RxMeta::head` i `buf_idx`.
- Putem `new_aead`, `new_aead256`, `new_aead256_shared` i `new_aegis` mogu se uključiti AES-128-GCM, smjerno AES-256-GCM s dijeljenim rotiranim ključevima ili AEGIS-128L, uz odgovarajuće `open_aead_in_place`, `open_aead256_in_place` i `open_aegis_in_place`.
- Svi konstruktori zadano uključuju provjeru smjera i klizni prozor ponavljanja od 2048 bita; tablica ponavljanja raste po potrebi od 8 pošiljatelja, pokrivajući višestazni prijenos i otkrivanje rupa na poslužitelju. `without_replay_guard` treba koristiti samo kada je viši sloj već proveo jednaku provjeru.
- Svi konstruktori putem `getrandom` svakoj vezi dodjeljuju zaseban 23-bitni ID pošiljatelja kako sestrinske putanje unutar iste sesije ne bi ponovno koristile isti nonce; `with_tx_ctr` prepisuje samo donjih 40 bita rednog broja paketa, a nakon iscrpljivanja vraća `mpath_link::Error::NonceExhausted`.
- Prozire sposobnosti `send_many` i grupnog slanja Linux GSO na temeljnoj vezi.

## Detalji procjene performansi

${ ./bench/detail.md }
