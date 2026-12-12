# Maskovanie a demultiplexovanie paketov na základe `ihash`

`mpath-obfs` poskytuje pre viacfaktorový prenos ľahké maskovanie tokov, overenie integrity značiek a smerovanie relácií s `O(1)` na zdieľaných portoch. V kombinácii s [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) možno priamo zabaliť ľubovoľnú asynchrónnu linku s nulovým kopírovaním.

Protokol ponúka dva pevné formáty hlavičiek: režim maskovania toku `ihash` má 20 bajtov (`wire_sid(8) | nonce(8) | tag(4)`), režim AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) má 32 bajtov (s navyše 16-bajtovou autentifikačnou značkou). Oba podporujú `O(1)` demultiplexovanie relácií na zdieľaných pevných portoch.

## Porovnanie výkonu

${ ./bench/overview.md }

## Použitie a rozhrania

```rust
//! Ukážka balenia na mieste pomocou `ObfsKey`, identifikácie relácie s `O(1)` a dekódovania na mieste.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Maskovanie číreho textu na mieste a zápis maskovacej hlavičky s kontrolnou značkou do prvých 20 bajtov
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Multiplexer zdieľaných portov dokáže extrahovať identifikátor relácie s `O(1)` bez uchovávania úplného stavu relácie
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Overenie značky a obnovenie rezu číreho textu na mieste
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Úplný kód nájdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` a formát rámikov

- `ObfsKey::from_uuid(uuid)`: odvodzuje ID smerovania relácie, osivo značky a soľ nonce zo 16-bajtového UUID relácie.
- `ObfsKey::peek_session_id(pkt)`: obnovuje `session_id()` z 20-bajtovej hlavičky bez dešifrovania užitočného zaťaženia.
- `seal_in_place` / `seal_into`: v režime `ihash` generuje rozlišovateľný nonce podľa smeru, XOR tok kľúča a 32-bitovú značku; keď je v `ObfsMode` zapnutý AEAD, poskytuje navyše `seal_aead_in_place`, `seal_aead256_in_place` a `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: overuje ID relácie a 32-bitovú značku a odmaskováva údaje na mieste.
- `open_in_place_table`: k uvedenému overeniu pridáva smerový bit a tabuľku replikácie pre viacerých odosielateľov, čo je vhodné pre server, ktorý pre rôzne cesty tej istej relácie zdieľa jednu tabuľku.

### Obalovač linky `ObfsLink`

Implementuje trait `AsyncLink<B>` z [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Odosielanie a prijímanie prebiehajú na mieste v `OwnedBuf` vrátenom volajúcim, bez dodatočného prideľovania vyrovnávacích búferov na halde.
- `recv_meta_bytes` dekóduje údaje priamo v `BytesMut`, pričom segmenty GRO zdieľajú rovnakú prijímaciu pamäť; `try_recv_mmsg` po miestnom overení odovzdá údaje bez presunu pomocou `RxMeta::head` a `buf_idx`.
- Pomocou `new_aead`, `new_aead256`, `new_aead256_shared` a `new_aegis` možno zapnúť AES-128-GCM, smerový AES-256-GCM so zdieľanými kľúčmi alebo AEGIS-128L; k tomu patria `open_aead_in_place`, `open_aead256_in_place` a `open_aegis_in_place`.
- Všetky konštruktory predvolene zapínajú overenie smeru a 2048-bitové posuvné okno replikácie; tabuľka replikácie sa podľa potreby rozširuje od 8 odosielateľov, čím pokrýva viacfaktorové cesty a fan-out sondovania na prekonávanie NAT na strane servera. `without_replay_guard` treba použiť iba vtedy, keď vyššia vrstva už vykonáva rovnaké overenie.
- Všetky konštruktory pomocou `getrandom` prideľujú každej linke nezávislé 23-bitové ID odosielateľa, takže sesterské cesty tej istej relácie nezdieľajú nonce; `with_tx_ctr` prepisuje iba dolných 40 bitov čísla paketov a po ich vyčerpaní vracia `mpath_link::Error::NonceExhausted`.
- Priepustne prenáša schopnosti `send_many` a hromadného odosielania Linux GSO na nižšej linke.

## Podrobnosti hodnotenia výkonu

${ ./bench/detail.md }
