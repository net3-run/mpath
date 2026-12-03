# קודק בינארי קליל

`mpath-codec` מספק לפרוטוקול ההעברה פרימיטיבי קידוד ופונדוד ידניים בסדר בתים גדול־קודן: מספרים שלמים באורך קבוע, מספרים שלמים משתני־אורך תקניים ב־LEB128, מספרים שלמים משתני־אורך עם קידומת דו־בית לפי RFC 9000 QUIC, וכן `Reader` המאפשר חיתוכים ללא העתקה.

סוגים מותאמים מחוברים באמצעות המאפיינים `Encode` / `Decode`, ללא תלות במסגרת סדרה וללא הקצאת בזרים ביניים.

## שימוש וממשות

```rust
//! הדגמת קידוד ופונדוד דו־כיווני בין Writer/Reader ומספרים שלמים משתני־אורך ב־QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // כתיבת מספר שלם משתנה־אורך תקני ב־LEB128 ומחרוזת
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // קריאה חזרה מאותו בזר ללא העתקה
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // מספר שלם משתנה־אורך עם קידומת דו־בית לפי RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` ו־`Decode`

`Encode::encode(&self, w: &mut Writer)` כותב לבזר הרוכז; `Decode::decode(&mut Reader)` קורא מחיתוך.

מומש עבור מספרים שלמים באורך קבוע, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` וזוגות. שרשורי בתים ומחרוזות מקודדים באורך LEB128 לפני התוכן; `Option` מסומן ב־`0` / `1`; כל המספרים השלמים בסדר בתים גדול־קודן.

`decode_exact` מפונדד את כל החיתוך ומדחה בתים מיותרים בסופו. עם הפעלת התכונה `bytes` נתמוכת נוספת ל־`Bytes`.

### `Writer` ו־`Reader`

`Writer::new(&mut [u8])` כותב מבזר קבוע; חריגה מהגבול מחזירה `BufferFull`; `position` / `rewind` משמשים להשלמה או לכתיבה חוזרת, ו־`fill_u32_be` מאפשר כתיבת אורך במיקום שמור. `finish` מחזירה את החיתוך שנכתב.

`Reader::new(&[u8])` קריאה ללא העתקה. `take(n)` מחזיר חיתוך מושאל, `take_rest` לוקח את החלק הנותר, `array::<N>()` מעתיק מערך באורך קבוע, `skip` מזיז את המעצור קדימה. `position` / `remaining` / `is_empty` משמשים לבדיקת גבולות.

### מספרים שלמים משתני־אורך

`varint::encoded_len` מחשבת את מספר הבתים ב־LEB128; `Writer::varint` ו־`Reader::varint` כותבים וקוראים, והפונדוד מדחה קידוד שאינו הקצר ביותר.

`varint::encode_quic` / `decode_quic` מטפלים בפורמט הקידומת־אורך דו־בית של RFC 9000; `quic_len` מחזיר את מספר הבתים הנדרשים (1, 2, 4 או 8), ו־`QUIC_MAX` הוא הערך המקסימלי.

### פונקציות עזר

- `encode_vec` / `decode_vec`: קידוד ופונדוד של וקטורים מקודדים באורך ללא מגבלת מספר; קיבולת הפונדוד מוגבלת על ידי הבתים הנותרים.
- `encode_slice` / `decode_vec_bounded`: למצבים הדורשים מגבלה מפורשת; הפונדוד מוגבל גם על ידי `max_len` וגם על ידי הבתים הנותרים.
- `encode_to_vec`: כותב לבזר ששוק; בהיתכנות `BufferFull` הבזר מתכפל אוטומטית.
- `encode_u32_framed`: כתיבה בבת אחת של `[u32_be אורך | תוכן]`.
- `encode_vec_uninit`: כתיבה ישירה לקיבולת לא־מוגדרת, תוך הימנעות מאיפוס הבתים.
