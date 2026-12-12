# Têkelandina pakêtan û ji-hevveqetandin li ser bingeha `ihash`

`mpath-obfs` ji bo veguhastina pir-riyê têkelandina sivik a herikînê, kontrola yekparetiya etîketan û rêçêkirina civînê ya `O(1)` li ser portên parvekirî pêşkêş dike; bi [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ve dikare her lînkaya asînkron a bê-kopiya sifir rasterast pêçane.

Protokol du cure serlêdanên sabît peyda dike: moda têkelandina herikînê ya `ihash` 20 bayt e (`wire_sid(8) | nonce(8) | tag(4)`), moda AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 bayt e (bi 16 bayt etîketa rastkirinê ya zêde), her du jî ji bo ji-hevveqetandina civînê ya `O(1)` di bin portên sabît ên parvekirî de piştgirî dikin.

## Berawirdkirina performansê

${ ./bench/overview.md }

## Bikaranîn û navgîn

```rust
//! Nîşandana pakêtkirina li cihê `ObfsKey`, naskirina civînê ya `O(1)` û vekirina li cihê.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Metna zelal li cihê tê têkelandin û 20 baytên pêşîn bi serlêdana têkelkirî û etîketa kontrolê tên nivîsandin.
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Parvekarê portên parvekirî bêyî ku rewşa tevahî ya civînê bihêle, dikare naskerê civînê bi `O(1)` derxe.
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Etîketê kontrol dike û parçeya metna zelal li cihê vedigere.
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Koda tevahî li [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) heye.

### `ObfsKey` û forma çarçoveyê

- `ObfsKey::from_uuid(uuid)`: ji UUID-ya civînê ya 16 baytî naskerê rêçêkirina civînê, tohumê etîketê û xwêya hejmarên tesadufî derdixe.
- `ObfsKey::peek_session_id(pkt)`: bêyî şifrekirina barê veşartî, ji serlêdana 20 baytî `session_id()` vedigere.
- `seal_in_place` / `seal_into`: di moda `ihash` de nonce-ya cuda li gorî aliyê, herikîna mifteyê ya XOR û etîketa 32-bitî çêdike; dema `ObfsMode` AEAD çalak dike, `seal_aead_in_place`, `seal_aead256_in_place` û `seal_aegis_in_place` jî pêşkêş dike.
- `open_in_place` / `open_shift`: naskerê civînê û etîketa 32-bitî kontrol dike û têkelandina li cihê radike.
- `open_in_place_table`: li ser kontrolên jorîn, bita aliyê û tabloya dubarekirinê ya gelek şandevan zêde dike; ji bo xizmetkarê ku ji bo heman civînê riyên gerok di yek tabloyê de parve dike guncaw e.

### Pêçandera lînkaya `ObfsLink`

Taybetmendiya `AsyncLink<B>` ya [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) pêk tîne:

- Pêvajoya şandin û wergirtinê di `OwnedBuf`-a ku aliyê bangker vedigere de li cihê tê kirin û kontrolkirin; bûferên zêde yên heapê nayin veqetandin.
- `recv_meta_bytes` rasterast li ser `BytesMut` li cihê pakêtan vedike; parçeyên GRO heman bîra wergirtinê parve dikin; `try_recv_mmsg` piştî kontrola li cihê, bi `RxMeta::head` û `buf_idx` bêyî veguhastina daneyan radest dike.
- Bi `new_aead`, `new_aead256`, `new_aead256_shared` û `new_aegis` re AES-128-GCM, AES-256-GCM-ya aliyî bi mifteyên dorhêlê yên parvekirî an AEGIS-128L dikarin bên çalak kirin; li gorî wan `open_aead_in_place`, `open_aead256_in_place` û `open_aegis_in_place` jî tên pêşkêşkirin.
- Hemû avaker bi awayê bingehîn kontrola aliyê û pencereya dubarekirinê ya 2048-bit çalak dikin; tabloya dubarekirinê ji 8 şandevan dest pê dike û li gorî pêdiviyê mezin dibe, da ku gelek riyên xizmetkar û belavkirina keşfên derbaskirina astengan bigire. Tenê dema ku qata jorîn jixwe kontrola heman cure kiribe, `without_replay_guard` tê bikaranîn da ku wê bigire.
- Hemû avaker bi `getrandom` ji bo her lînkayê naskerê şandevanê 23-bitî yê serbixwe veqetînin, da ku riyên bira yên heman civînê nonce-ya hevpar bi kar neynin; `with_tx_ctr` tenê 40 bitên jêrîn ên hejmarê pakêtê diguherîne, û dema ku ew biqede `mpath_link::Error::NonceExhausted` vedigere.
- Kapasîteyên şandina komî ya `send_many` ya lînkaya binîn û GSO-ya Linuxê bi awayê şeffaf derbas dike.

## Hûrguliyên nirxandina performansê

${ ./bench/detail.md }
