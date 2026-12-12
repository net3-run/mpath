# Pakketobfuskasie en demultipleksering gebaseer op `ihash`

`mpath-obfs` bied liggewig stroomobfuskasie, etiketintegriteitskontrole en `O(1)`-sessieroepering oor gedeelde poorte vir multipad-oordrag; saam met [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kan dit enige nul-kopie-asynchrone skakel direk omhul.

Die protokol bied twee vaste pakketkoppe: die `ihash`-stroomobfuskasiemodus is 20 grepe (`wire_sid(8) | nonce(8) | tag(4)`), en die AEAD-modusse (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) is 32 grepe (met bykomende 16-greep-autentiseringsetiket), en albei ondersteun `O(1)`-sessiedemultipleksering oor gedeelde vaste poorte.

## Prestasievergelyking

${ ./bench/overview.md }

## Gebruik en koppelvlak

```rust
//! Demonstreer `ObfsKey` se in-plek-versegeling, `O(1)`-sessie-identifisering en in-plek-ontseëling.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Obfuskeer die klarteks in plek en skryf die obfuskasiekop en kontrole-etiket in die eerste 20 grepe.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Die gedeelde-poort-multiplekser kan die sessie-identifiseerder in `O(1)` onttrek sonder om die volledige sessietoestand te hou.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Kontroleer die etiket en herstel die klartekssnit in plek.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Volledige kode in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` en raamformaat

- `ObfsKey::from_uuid(uuid)`: lei die sessieroeper-ID, etiket-saad en nonce-sout af uit die 16-greep-sessie-UUID.
- `ObfsKey::peek_session_id(pkt)`: herstel `session_id()` uit die 20-greep-pakketkop sonder om die vrag te ontsluit.
- `seal_in_place` / `seal_into`: genereer in `ihash`-modus 'n rigtingonderskeidende nonce, XOR-sleutelstroom en 32-bis-etiket; wanneer `ObfsMode` AEAD aktiveer, word `seal_aead_in_place`, `seal_aead256_in_place` en `seal_aegis_in_place` bykomend verskaf.
- `open_in_place` / `open_shift`: verifieer die sessie-ID en 32-bis-etiket en verwyder die obfuskasie in plek.
- `open_in_place_table`: voeg by bogenoemde kontroles 'n rigtingbis en 'n herhalingstabel vir veelvuldige afsenders; geskik vir die bediener om een tabel te hergebruik vir die swerfpaaie van dieselfde sessie.

### `ObfsLink`-skakelomhulsel

Implementeer [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) se `AsyncLink<B>`-kenmerk:

- Die stuur- en ontvangsproses voltooi in-plek-verwerking en -verifikasie binne die `OwnedBuf` wat deur die oproeper teruggegee word, sonder bykomende hoopbuffer-toekenning.
- `recv_meta_bytes` ontsluit direk in plek op `BytesMut`, en GRO-segmente deel dieselfde ontvangsgeheue; `try_recv_mmsg` verifieer in plek en lewer sonder datakopie deur `RxMeta::head` en `buf_idx`.
- Met `new_aead`, `new_aead256`, `new_aead256_shared` en `new_aegis` kan AES-128-GCM, rigtingsgerigte AES-256-GCM met gedeelde ronde-sleutels of AEGIS-128L geaktiveer word, met ooreenstemmende `open_aead_in_place`, `open_aead256_in_place` en `open_aegis_in_place`.
- Alle konstruktors aktiveer standaard rigtingsverifikasie en 'n glyende herhalingsvenster van 2048 bisse; die herhalingstabel groei op aanvraag vanaf 8 afsenders en dek die bediener se multipad- en gatboor-uitwaaiering. Gebruik `without_replay_guard` slegs om dit te deaktiveer wanneer die boonste laag reeds dieselfde verifikasie doen.
- Alle konstruktors ken via `getrandom` 'n onafhanklike 23-bis-afsender-ID aan elke skakel toe, sodat broerpaaie van dieselfde sessie nie dieselfde nonce hergebruik nie; `with_tx_ctr` oorskryf slegs die lae 40 bisse van die pakketvolgnommer en gee `mpath_link::Error::NonceExhausted` terug wanneer dit uitgeput is.
- Deurvoer die onderliggende skakel se `send_many` en Linux GSO se vermoë om in bondels te stuur.

## Prestasie-evalueringsbesonderhede

${ ./bench/detail.md }
