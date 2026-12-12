# Maskimi i paketave dhe demultipleximi bazuar në `ihash`

`mpath-obfs` ofron maskim të lehtë të rrjedhës, verifikim integriteti etiketash dhe rrugëtim `O(1)` i seancave përmes porteve të përbashkëta për transmetim shumërrugor; i përbashkuar me [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), mund të mbështjellë drejtpërdrejt çdo lidhje asinkrone zero-kopjim.

Protokolli ofron dy lloje fikse të kokave të paketave: moda e maskimit të rrjedhës `ihash` përdor 20 bajte (`wire_sid(8) | nonce(8) | tag(4)`), ndërsa moda AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) përdor 32 bajte (duke përfshirë edhe një etiketë autentikimi 16-bajtëshe); të dyja mbështesin demultipleximin `O(1)` të seancave nën porta të përbashkëta fikse.

## Krahasimi i performancës

${ ./bench/overview.md }

## Përdorimi dhe ndërfaqet

```rust
//! Demonstrim i paketimit në vend, identifikimit `O(1)` të seancave dhe çpaketimit në vend të `ObfsKey`.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Maskon në vend tekstin e thjeshtë dhe shkruan kokën e maskuar dhe etiketën e kontrollit në 20 bajtet e para
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Ripërdoruesi i porteve të përbashkëta mund të nxjerrë identifikuesin e seancës në O(1) pa mbajtur gjendjen e plotë të seancës
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Verifikon etiketën dhe rikthen në vend segmentin e tekstit të thjeshtë
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Kodi i plotë gjendet në [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` dhe formati i kuadrit

- `ObfsKey::from_uuid(uuid)`: nxjerr ID-në e rrugëtimit të seancës, farën e etiketës dhe kripën e numrit të rastësishëm nga UUID-ja 16-bajtëshe e seancës.
- `ObfsKey::peek_session_id(pkt)`: rikthen `session_id()` nga koka 20-bajtëshe pa e dekriptuar ngarkesën.
- `seal_in_place` / `seal_into`: në modën `ihash` gjenerojnë nonce me dallim drejtimi, rrjedhë çelësi XOR dhe etiketë 32-bitëshe; kur `ObfsMode` aktivizon AEAD, ofrohen gjithashtu `seal_aead_in_place`, `seal_aead256_in_place` dhe `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: verifikojnë ID-në e seancës dhe etiketën 32-bitëshe dhe heqin maskimin në vend.
- `open_in_place_table`: shton verifikimin e bitit të drejtimit dhe tabelën e ripërtëritjes për shumë dërgues, e përshtatshme për shërbyesit që ripërdorin një tabelë të vetme për rrugët roaming të së njëjtës seance.

### Mbështjellësi i lidhjes `ObfsLink`

Përmbush karakteristikën `AsyncLink<B>` të [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Proceset e dërgimit dhe marrjes kryhen në vend dhe verifikohen brenda `OwnedBuf`-it të kthyer nga thirrësi, pa alokuar tamponë shtesë në grumbull.
- `recv_meta_bytes` çpaketon drejtpërdrejt në `BytesMut` në vend, dhe segmentet GRO ndajnë të njëjtën memorie marrëse; `try_recv_mmsg` pas verifikimit në vend e dorëzon pa zhvendosje përmes `RxMeta::head` dhe `buf_idx`.
- Përmes `new_aead`, `new_aead256`, `new_aead256_shared` dhe `new_aegis` mund të aktivizohen AES-128-GCM, AES-256-GCM me dallim drejtimi dhe çelës të përbashkët rrotullues, ose AEGIS-128L; përkatësisht ofrohen `open_aead_in_place`, `open_aead256_in_place` dhe `open_aegis_in_place`.
- Të gjithë konstruktorët aktivizojnë në mënyrë të parazgjedhur verifikimin e drejtimit dhe dritaren rrëshqitëse 2048-bitëshe të ripërtëritjes; tabela e ripërtëritjes zgjerohet sipas nevojës duke filluar nga 8 dërgues, duke mbuluar shumërrugëzimin dhe shpërndarjen e zbulimit të vrimave të shërbyesit. Përdoruni `without_replay_guard` për ta çaktivizuar vetëm kur shtresa e sipërme ka kryer tashmë verifikime të ngjashme.
- Të gjithë konstruktorët përdorin `getrandom` për të alokuar një ID dërguesi të pavarur 23-bitësh për çdo lidhje, që rrugët motra të së njëjtës seance të mos ripërdorin nonce; `with_tx_ctr` zëvendëson vetëm 40 bitët e poshtëm të numrit të paketës dhe, kur shteron, kthen `mpath_link::Error::NonceExhausted`.
- Përcjell pa ndryshim aftësitë `send_many` të lidhjes bazë dhe dërgimin në grupe të Linux GSO.

## Detajet e vlerësimit të performancës

${ ./bench/detail.md }
