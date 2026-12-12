# Paketobfusering og demultipleksing basert på `ihash`

`mpath-obfs` gjev lettvekta stroomobfusering, etikettintegritetskontroll og `O(1)`-sessjonsruting for delt port til multipath-overføring. Saman med [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) kan han direkte pakke inn vilkårlege nullkopierande asynkrone lenkjer.

Protokollen gjev to faste pakkehovud: `ihash`-stroomobfuseringsmodus er 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), AEAD-modus (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) er 32 byte (med eit ekstra 16-byte autentiseringsetikett). Begge støttar `O(1)`-sessjonsdemultipleksing under ei delt fast port.

## Ytings samanlikning

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer `ObfsKey`-stadpakking, `O(1)`-sessjonsidentifisering og stadvis depakking.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Obfuserer klarskriftet stadvis og skriv obfuseringshovudet og valideringsetiketten i dei første 20 byte
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Delt-port-reuser hentar ut sessjonsidentifikatoren i O(1) utan å halde full sessjonsstatus
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Validerer etiketten og gjenopprettar klarskriftsnuttet stadvis
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Den fulle koden finnast i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` og rammeformat

- `ObfsKey::from_uuid(uuid)`: Herleider sessjonsruting-ID, etikettsæde og tilfellefrø frå ein 16-byte sessjons-UUID.
- `ObfsKey::peek_session_id(pkt)`: Gjenopprettar `session_id()` frå 20-byte-pakkehovudet utan å dekryptere lasten.
- `seal_in_place` / `seal_into`: I `ihash`-modus genererer ein rettningsdiskriminerande nonce, XOR-nøkkelstrøym og 32-bits-etikett; når AEAD er slått på i `ObfsMode`, er det i tillegg tilgjengeleg `seal_aead_in_place`, `seal_aead256_in_place` og `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: Validerer sessjons-ID og 32-bits-etikett og fjernobfuserer stadvis.
- `open_in_place_table`: Legg til rettsbit og fleirsendar-replaysbord i tillegg til ovannevnte validering. Passa for tenarsida til å gjenbruke eitt bord for rømande vegar i same sessjon.

### `ObfsLink` lenkepakkar

Implementerer `AsyncLink<B>`-trekket frå [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Sende- og mottaksprosessen blir utført stadvis i `OwnedBuf` som kallar part gir attende, utan ytterlegare haugtildeleingar.
- `recv_meta_bytes` depakkar direkte stadvis på `BytesMut`; GRO-segment del same mottaksminne; `try_recv_mmsg` validerer stadvis og leverer nullkopiering via `RxMeta::head` og `buf_idx`.
- Med `new_aead`, `new_aead256`, `new_aead256_shared` og `new_aegis` kan ein slå på AES-128-GCM, retningsbasert AES-256-GCM med delt rulleringsnøkkel eller AEGIS-128L, med tilsvarende `open_aead_in_place`, `open_aead256_in_place` og `open_aegis_in_place`.
- Alle konstruktørar slår standardvis på rettsvalidering og ein 2048-bits rullande replay-vindauge; replay-bordet veks frå 8 sendarar etter behov og dekkjer multipath og hullboring-probering på tenarsida. Bruk `without_replay_guard` til å slå av berre når øvste lag allereie gjer tilsvarande validering.
- Alle konstruktørar tildeler via `getrandom` eitt eige 23-bits sendar-ID for kvar lenke, slik at syskenvegar i same sessjon ikkje gjenbruker nonce; `with_tx_ctr` skriv berre over dei låge 40 bita i pakkerøynadet, og gjev `mpath_link::Error::NonceExhausted` når den er uttømmt.
- Gjennomfør underlagslenkens `send_many` og Linux GSO-samlesending.

## Ytingstesting – detaljar

${ ./bench/detail.md }
