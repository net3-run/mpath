# הודעות מישור בקרה מנותקות

מגדירה אופציות פתיחת מישור הבקרה וממשל תעלות האיתות. השכבה העליונה משדרת ומקבלת רק מעטפות `ControlMsg` וככתובות `PeerEndpoint`, בלי צורך להבין NAT, חורר או סוגי מישור נתונים; החלפת השכבה התחתונה ל-SSH, ריליי או מעבר מותאם אישית – קוד שכבת הפרוטוקול נשאר ללא שינוי.

ההודעות מנחות לפי מרחב השם של `kind`, ו-`req_id` שוויין בין בקשות לתגובות; הנטען יכול להכיל כל סוג [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

## שימוש וממשק

```rust
//! הדגמה: שני ערוצי בקרה בזיכרון מחליפים ControlMsg, וכן קידוד/פיעוד של קצוות ונטען.

use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};

use mpath_ctl::{
  ControlChannel, ControlMsg, Error, NS_SESSION, PeerEndpoint, Result, decode_payload,
  encode_payload_vec,
};

struct MemChannel {
  remote: PeerEndpoint,
  tx: Rc<RefCell<VecDeque<ControlMsg>>>,
  rx: Rc<RefCell<VecDeque<ControlMsg>>>,
}

impl ControlChannel for MemChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> Result<()> {
    self.tx.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv(&self) -> Result<ControlMsg> {
    self.rx.borrow_mut().pop_front().ok_or(Error::Closed)
  }

  async fn close(&self) -> Result<()> {
    Ok(())
  }
}

// waker שלא מבצע פעולה: ה-future של ערוץ הזיכרון תמיד מוכן מיד
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable של יישום ריק לא יפיק מצביע data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ערוץ זיכרון לא ייתלה"),
  }
}

fn main() -> Result<()> {
  let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
  let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
  let cli = MemChannel {
    remote: PeerEndpoint::direct(b"node-b"),
    tx: Rc::clone(&a_to_b),
    rx: Rc::clone(&b_to_a),
  };
  let srv = MemChannel {
    remote: PeerEndpoint::direct(b"node-a"),
    tx: b_to_a,
    rx: a_to_b,
  };

  // כל סוג mpath-codec יכול לקודד כנטען להודעת בקרה
  let payload = encode_payload_vec(&(7u32, "hi"))?;
  let msg = ControlMsg::new(*NS_SESSION.start(), 1, payload);
  assert!(msg.in_namespace(&NS_SESSION));

  block_ready(cli.send(&msg))?;
  let got = block_ready(srv.recv())?;
  let (id, text): (u32, String) = decode_payload(&got.payload)?;
  assert_eq!((id, text.as_str()), (7, "hi"));

  assert_eq!(srv.remote_endpoint(), &PeerEndpoint::direct(b"node-a"));
  block_ready(cli.close())?;
  Ok(())
}
```

### `ControlMsg`

`ControlMsg { kind, req_id, payload }` היא המעטפה היחידה בסביבת הסימון. הקידוד: `[u16 kind | u32 req_id | varint אורך | payload]`, גודל נטען מקסימלי `MAX_MSG_PAYLOAD` (64 KiB); עיבור מגביל מחזיר שגיאה.

`new(kind, req_id, payload)` יוצר הודעה; `in_namespace(&RangeInclusive<u16>)` בודק האם `kind` שייך למרחב השם שצוין.

### מרחבי שם

| קבוע            | טווח            | שימוש                                    |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | אימות סשן ומשא ומתן meta-נתונים רב-נתיבי |
| `NS_PUNCH`      | 0x0100..=0x01FF | החלפת הגדרות חורר ותיאום פתיחה בו-זמנית  |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | חורר רב-פורט ב-NAT קונוסי                |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | צפיית צעדים וסריקת פורטים ב-NAT סימטרי   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | פתיחה בו-זמנית ב-TCP                     |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | הרחבות מותאמות של האפליקציה              |

### `PeerEndpoint` ו-`EndpointKind`

`EndpointKind` הוא `Direct`, `Relay`, `Ssh` או `Custom(u8)`, ומציין את הרשת הבסיסית לפתיחת ערוץ הבקרה. `PeerEndpoint { kind, addr }` שומר על תוויות כתובת לא-שקופות; `new(kind, addr)`, `direct`, `relay`, `ssh` משמשים לבנייה; גודל כתובת מקסימלי `MAX_ENDPOINT_LEN` (1024 בתים).

### `ControlChannel`

ערוץ בקרה שהוקם דורש יישום ארבעה שיאים אסינכרוניים בלבד:

- `remote_endpoint()`: כתובת הצד השני.
- `send(&ControlMsg)`: שולח הודעה אחת.
- `recv()`: מקבל את ההודעה הבאה; בעת סגירת הערוץ מחזיר `Closed`.
- `close()`: סוגר את הערוץ.

ה-future המוחזר אינו כפוף להגבלת `Send`, ולכן מודל thread-per-core יכול להשתמש בו ישירות.

### קידוד/פיעוד נטען

- `encode_payload_vec(value)`: קידוד ישירות על ה-heap, מבלי buf זמני.
- `decode_payload::<T>(payload)`: פיעוד נטען מלא; דוחה תווים עודפים בסוף.

### שגיאות

`Error` מכסה שגיאות קידוד/פיעוד `Codec`, שגיאות I/O `Io`, שגיאות מותאמות `Custom`, סגירת ערוץ `Closed`, עיבור מגביל אורך `TooLarge`, אי-תאם סוג הודעה `UnexpectedKind { expected, got }` וזמן תוקף `Timeout`.
