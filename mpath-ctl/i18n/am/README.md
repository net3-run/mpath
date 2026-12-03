# የተነጣጠለ የቁጥጥር አውሮፕላን መልእክት

የቁጥጥር አውሮፕላን ማስጀመሪያና የሲግናል ቻናል ረቂቅ ፍቺ። የላይኛው ንብርብር የሚልከውና የሚቀበለው `ControlMsg` ፖስታና `PeerEndpoint` አድራሻ ብቻ ነው፤ NAT፣ ቀዳዳ መቦረቅ ወይም የውሂብ አውሮፕላን ዓይነቶችን ማወቅ አያስፈልገውም፤ የታችኛውን ንብርብር በ SSH፣ በሪሌይ ወይም በብጁ ማስተላለፊያ ሲተካ የፕሮቶኮል ንብርብር ኮድ አይለወጥም።

መልእክቶች `kind` ከሚካተትበት የስም ቦታ አንጻር ይመክራሉ፤ ጥያቄና ምላሽ በ `req_id` ይተሳሰራሉ፤ ጭነቱ ማንኛውንም የ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ዓይነት ሊይዝ ይችላል።

## አጠቃቀምና በይነገጽ

```rust
//! ሁለት የማህደረ ትውስታ የቁጥጥር ቻናሎች ControlMsg ሲለዋወጡ ያሳያል፤ እንዲሁም አድራሻና ጭነትን ኢንኮድ/ዲኮድ ያደርጋል።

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

// ምንም የማይሠራ waker፦ የማህደረ ትውስታ ቻናል future ሁልጊዜ ወዲያውኑ ዝግጁ ነው
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: ባዶ ትግበራ ያለው vtable የ data ጠቋሚን አይጠቅስም
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("የማህደረ ትውስታ ቻናል አይተኛም"),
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

  // ማንኛውም የ mpath-codec ዓይነት እንደ ቁጥጥር መልእክት ጭነት ሊኢንኮድ ይችላል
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

`ControlMsg { kind, req_id, payload }` ብቸኛው የመስመር ላይ ፖስታ ነው። እንደ `[u16 kind | u32 req_id | varint ርዝመት | payload]` ይኢንኮዳል፤ የጭነት ጣሪያው `MAX_MSG_PAYLOAD` (64 KiB) ነው፤ ከጣሪያው በላይ ከሆነ ስህተት ይመለሳል።

`new(kind, req_id, payload)` መልእክት ይገነባል፤ `in_namespace(&RangeInclusive<u16>)` `kind` በተጠቀሰው የስም ቦታ ውስጥ መሆኑን ይወስናል።

### የስም ቦታ

| ቋሚ              | ክልል             | ዓላማ                                |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | የክፍለ ጊዜ መጨባበጥና የብዙ መንገድ ሜታዳታ ድርድር  |
| `NS_PUNCH`      | 0x0100..=0x01FF | የቀዳዳ ውቅር ልውውጥና በአንድ ጊዜ መክፈት ማስተባበር |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | የኮን NAT ብዙ ወደብ ቀዳዳ መቦረቅ            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | የሲሜትሪክ NAT ደረጃ ትንበያና የወደብ ቅኝት      |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP በአንድ ጊዜ መክፈት                   |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | የመተግበሪያ ብጁ ማራዘሚያዎች                 |

### `PeerEndpoint` እና `EndpointKind`

`EndpointKind` `Direct`፣ `Relay`፣ `Ssh` ወይም `Custom(u8)` ነው፤ የቁጥጥር ቻናሉ የሚጀመርበትን የታችኛውን አውታረ መረብ ይወክላል። `PeerEndpoint { kind, addr }` ግልጽነት የሌለውን የአድራሻ ባይት ያስቀምጣል፤ `new(kind, addr)`፣ `direct`፣ `relay`፣ `ssh` ለመገንባት ያገለግላሉ፤ የአድራሻ ጣሪያው `MAX_ENDPOINT_LEN` (1024 ባይት) ነው።

### `ControlChannel`

የተመሠረተ የቁጥጥር ቻናል አራት አሲንክ ዘዴዎችን ብቻ መተግበር ይኖርበታል፦

- `remote_endpoint()`፦ የተቃራኒው ወገን አድራሻ።
- `send(&ControlMsg)`፦ አንድ መልእክት ይልካል።
- `recv()`፦ ቀጣዩን መልእክት ይቀበላል፤ ቻናሉ ሲዘጋ `Closed` ይመልሳል።
- `close()`፦ ቻናሉን ይዘጋል።

የሚመለሰው future የ `Send` ገደብ የለውም፤ በእያንዳንዱ ኮር ክር (thread-per-core) ሞዴል በቀጥታ መጠቀም ይቻላል።

### የጭነት ኢንኮዲንግና ዲኮዲንግ

- `encode_payload_vec(value)`፦ በቀጥታ በሂፕ ላይ ይኢንኮዳል፤ ጊዜያዊ ቋትን ያስወግዳል።
- `decode_payload::<T>(payload)`፦ ሙሉውን ጭነት ዲኮድ ያደርጋል፤ ተከታይ ባይቶችን ውድቅ ያደርጋል።

### ስህተቶች

`Error` የኢንኮዲንግ/ዲኮዲንግ ስህተት `Codec`፣ የ I/O ስህተት `Io`፣ ብጁ ስህተት `Custom`፣ ቻናል መዘጋት `Closed`፣ ርዝመት መብለጥ `TooLarge`፣ የመልእክት ዓይነት አለመመሳሰል `UnexpectedKind { expected, got }` እና ጊዜ ማለፍ `Timeout` ይሸፍናል።
