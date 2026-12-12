# በ `ihash` ላይ የተመሠረተ የፓኬጅ ማደናገጥና ማጣራት

`mpath-obfs` ለባለብዙ መንገድ ማስተላለፍ ቀላል የፍሰት ማደናገጥ፣ የመለያ ሙሉነት ማረጋገጥ እና በጋራ መሥሪያ ቁጥር ሥር `O(1)` የስብስብ መንገድ ያቀርባል፤ ከ [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ጋር በመጠቀም ማንኛውንም ዜሮ-ኮፒ አሲንክሮኒስ ሊንክ በቀጥታ ማሸፈን ይቻላል።

ፕሮቶኮሉ ሁለት የቋሚ ራስ ማኅተም ዓይነቶችን ያቀርባል፦ `ihash` የፍሰት ማደናገጥ ሁነታ 20 ባይት (`wire_sid(8) | nonce(8) | tag(4)`) ሲሆን፣ የ AEAD ሁነታ (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) ደግሞ 32 ባይት (ተጨማሪ 16 ባይት የማረጋገጫ መለያ) ነው፤ ሁለቱም በጋራ ቋሚ መሥሪያ ቁጥር ሥር `O(1)` የስብስብ ማጣራትን ይደግፋሉ።

## የአፈጻጸም ንጽጽር

${ ./bench/overview.md }

## አጠቃቀምና መገናኛ

```rust
//! የ `ObfsKey` በቦታው ላይ ማሸፈን፣ `O(1)` የስብስብ መለየት እና በቦታው ላይ ማጥቃት ማሳያ።

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ግልጽ ጽሑፍን በቦታው ላይ አደናግጠው በመጀመሪያዎቹ 20 ባይቶች ላይ የማደናገጫ ራስ ማኅተምና የማረጋገጫ መለያ ይጻፋል።
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // በጋራ መሥሪያ ቁጥር ማጣራት ሙሉ የስብስብ ሁኔታን ሳይይዝ `session_id`ን በ `O(1)` ማውጣት ይችላል።
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // የማረጋገጫ መለያውን በማረጋገጥ ግልጽ ጽሑፍን በቦታው ላይ ይመልሳል።
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

ሙሉውን ኮድ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) ላይ ያግኙ።

### `ObfsKey` እና የፍሬም ቅርጽ

- `ObfsKey::from_uuid(uuid)`፦ ከ16 ባይት የስብስብ UUID የስብስብ መንገድ መለያ፣ የመለያ ዘር እና የዘፈቀደ ቁጥር ጨማሪ ያመነጫል።
- `ObfsKey::peek_session_id(pkt)`፦ ጭነቱን ሳይለስ ከ20 ባይት ራስ ማኅተም `session_id()`ን ይመልሳል።
- `seal_in_place` / `seal_into`፦ በ `ihash` ሁነታ የአቅጣጫን የሚለይ nonce፣ የ XOR ቁልፍ ፍሰት እና 32-ቢት መለያ ይፈጥራል፤ `ObfsMode` AEADን ሲያቀላቅል `seal_aead_in_place`፣ `seal_aead256_in_place` እና `seal_aegis_in_place`ንም ይሰጣል።
- `open_in_place` / `open_shift`፦ የስብስብ መለያውንና 32-ቢት መለያውን በማረጋገጥ በቦታው ላይ ማደናገጥን ያስወግዳል።
- `open_in_place_table`፦ ከላይ ማረጋገጫ በተጨማሪ የአቅጣጫ ቢትና የባለብዙ ላኪዎች የድጋሚ ልኬት ሰንጠረዥን ይጨምራል፤ ይህ ለአገልጋይ በአንድ ስብስብ ውስጥ ያሉ የሮሚንግ መንገዶችን በአንድ ሰንጠረዥ ለመጠቀም ምቹ ነው።

### `ObfsLink` ሊንክ ማሸፈኛ

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) የ `AsyncLink<B>` ባህሪን ያፈጻጽማል፦

- የማስተላለፍና የመቀበል ሂደቶች በጠራሚው በሚመለሰው `OwnedBuf` ውስጥ በቦታው ላይ ተከናውነው ይረጋገጣሉ፤ ተጨማሪ የሂፍ ቡፈር አይመደብም።
- `recv_meta_bytes` በቀጥታ በ `BytesMut` ላይ በቦታው ላይ ይገልብጣል፤ የ GRO ክፍሎችም ተመሳሳይ የመቀበል ሜሞሪን ይጋራሉ፤ `try_recv_mmsg` በቦታው ላይ ካረጋገጠ በኋላ በ `RxMeta::head` እና `buf_idx` አማካይነት ያለማንቀሳቀስ ያስተላልፋል።
- `new_aead`፣ `new_aead256`፣ `new_aead256_shared` እና `new_aegis` አማካይነት AES-128-GCM፣ የጋራ የሚቀየር ቁልፍ ያለው የአቅጣጫ AES-256-GCM ወይም AEGIS-128Lን ማብራት ይቻላል፤ በተመሳሳይ `open_aead_in_place`፣ `open_aead256_in_place` እና `open_aegis_in_place` ይሰጣሉ።
- ሁሉም ገንቢዎች በነባሪ የአቅጣጫ ማረጋገጥንና 2048-ቢት የሚንቀሳቀስ የድጋሚ ልኬት መስኮትን ያቀላቅላሉ፤ የድጋሚ ልኬት ሰንጠረዡ ከ8 sender ጀምሮ በፍላጎት ይሰፋል፣ ይህም የአገልጋይን ባለብዙ መንገድና የ NAT traversal ማስፋፊያ ይሸፍናል። `without_replay_guard`ን የሚጠቀሙት የላይኛው ንብርብር ተመሳሳይ ማረጋገጫ ያደረገበት ጊዜ ብቻ ነው።
- ሁሉም ገንቢዎች በ `getrandom` አማካይነት ለእያንዳንዱ ሊንክ 23-ቢት የላኪ መለያ ይመድባሉ፤ ይህ በአንድ ስብስብ ውስጥ ያሉ የወንድም መንገዶች nonceን እንዳይጋሩ ያደርጋል፤ `with_tx_ctr` የታችኛውን 40-ቢት የፓኬጅ ቁጥር ብቻ ይተካል፤ ቁጥሩ ሲያልቅ `mpath_link::Error::NonceExhausted`ን ይመልሳል።
- የታችኛውን ሊንክ `send_many` እና የ Linux GSO የቡድን ልኬት ችሎታ በቀጥታ ያስተላልፋል።

## የአፈጻጸም ግምገማ ዝርዝር

${ ./bench/detail.md }
