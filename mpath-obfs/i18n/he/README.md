# ערפול חבילות ופירוק משותף מבוססי `ihash`

`mpath-obfs` מספק העברה רב-מסלולית עם ערפול זרם קל, אימות שלמות תגים וניתוב מפגשים ב-`O(1)` תחת פורט משותף; בשילוב עם [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) ניתן לארוז ישירות כל קישור אסינכרוני ללא העתקה.

הפרוטוקול מציע שני סוגי ראשי חבילה קבועים: מצב ערפול הזרם `ihash` הוא בגודל 20 בתים (`wire_sid(8) | nonce(8) | tag(4)`), ומצב AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) הוא בגודל 32 בתים (כולל תג אימות נוסף של 16 בתים); שני המצבים תומכים בפירוק משותף של מפגשים ב-`O(1)` תחת פורט קבוע משותף.

## השוואת ביצועים

${ ./bench/overview.md }

## שימוש וממשקים

```rust
//! הדגמה של אריזה במקום עם `ObfsKey`, זיהוי מפגשים ב-`O(1)` ופירוק במקום.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ערפול טקסט גלוי במקום וכתיבת ראש ערפול ותג אימות ל-20 הבתים הראשונים
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // משתמש פורט משותף יכול לחלץ מזהה מפגש ב-O(1) ללא אחיזת מצב המפגש המלא
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // אימות התג ושחזור פרוק הטקסט הגלוי במקום
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

הקוד המלא זמין ב-[examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` ופורמט המסגרת

- `ObfsKey::from_uuid(uuid)`: מפיק מ-UUID של מפגש בגודל 16 בתים את מזהה הניתוב, זרע התג ומלח המספר האקראי.
- `ObfsKey::peek_session_id(pkt)`: מחזיר את `session_id()` מראש החבילה בגודל 20 בתים ללא פירוש העומס.
- `seal_in_place` / `seal_into`: במצב `ihash` מייצרים nonce המבדיל כיוון, זרם מפתח XOR ותג של 32 סיביות; כאשר `ObfsMode` מפעיל AEAD מסופקים גם `seal_aead_in_place`, `seal_aead256_in_place` ו-`seal_aegis_in_place`.
- `open_in_place` / `open_shift`: מאמתים את מזהה המפגש ואת התג של 32 הסיביות ומסירים את הערפול במקום.
- `open_in_place_table`: מוסיף לאימותים שלעיל ביט כיוון ולוח מניעת חזרה מרובה שולחים; מתאים לשרת המשתמש באותו לוח עבור מסלולי נדידה של אותו מפגש.

### ארוז קישור `ObfsLink`

מיישם את מאפיין `AsyncLink<B>` של [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- תהליכי השליחה והקבלה מבוצעים במקום ובתוך `OwnedBuf` שהמקרא מחזיר, ללא הקצאת ממשק זמני נוספת.
- `recv_meta_bytes` פורק ישירות ב-`BytesMut` במקום, ופרקי GRO משתפים את אותה חטיבת זיכרון; `try_recv_mmsg` מאמת במקום ומסר את הנתונים ללא העתקה באמצעות `RxMeta::head` ו-`buf_idx`.
- באמצעות `new_aead`, `new_aead256`, `new_aead256_shared` ו-`new_aegis` ניתן להפעיל AES-128-GCM, AES-256-GCM כיווני עם מפתח משותף, או AEGIS-128L; בהתאם מסופקים `open_aead_in_place`, `open_aead256_in_place` ו-`open_aegis_in_place`.
- כל הבונים מפעילים כברירת מחדל אימות כיוון וחלון מוחלק למניעת חזרה בגודל 2048 סיביות; לוח המניעת החזרה גדל לפי הצורך החל מ-8 שולחים ומכסה את התפוצה של מסלולים מרובים ואת גילוי חורים בצד השרת. יש להשתמש ב-`without_replay_guard` כדי להשבית זאת רק כאשר השכבה העליונה כבר מבצעת אימות דומה.
- כל הבונים מקצים באמצעות `getrandom` מזהה שולח ייחודי של 23 סיביות לכל קישור, כך שמסלולים אחים של אותו מפגש אינם משתפים nonce; `with_tx_ctr` מחליף רק את 40 הסיביות הנמוכות של מונה החבילות וכאשר הוא מתכלה מחזיר `mpath_link::Error::NonceExhausted`.
- מעביר הלאה את יכולת `send_many` של הקישור התחתון ואת שליחת GSO המצטברת של Linux.

## פרטי הערכת הביצועים

${ ./bench/detail.md }
