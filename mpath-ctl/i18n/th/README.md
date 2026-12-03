# ข้อความ Control Plane แบบไม่ผูกติด

กำหนดการเริ่มต้น Control Plane และการสรุปความของช่องทางสัญญาณ (signaling channel) ระดับบนส่งและรับเฉพาะ envelope `ControlMsg` และ address `PeerEndpoint` โดยไม่ต้องเข้าใจ NAT, การเจาะ (hole punching) หรือประเภทของ Data Plane; เมื่อเปลี่ยน layer ใต้สุดเป็น SSH, Relay หรือการส่งข้อมูลแบบกำหนดเอง, โค้ดของ layer โปรโตคอลจะยังคงเดิม。

ข้อความถูก route ตาม namespace ของ `kind` โดยใช้ `req_id` เชื่อม request กับ response; payload รองรับชนิดข้อมูล [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ใด ๆ。

## การใช้งานและส่วนต่อประสาน

```rust
//! ตัวอย่างการแลกเปลี่ยน ControlMsg ระหว่างช่องทางควบคุมในหน่วยความจำสองช่องทาง พร้อม encode/decode endpoint และ payload。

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

// waker ที่ไม่ทำอะไร: future ของช่องทางหน่วยความจำพร้อมใช้ทันทีเสมอ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable ของ implementation ว่างเปล่าจะไม่ dereference ตัวชี้ data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ช่องทางหน่วยความจำจะไม่มีวัน pending"),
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

  // ชนิดข้อมูล mpath-codec ใด ๆ ก็ encode เป็น payload ของข้อความควบคุมได้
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

`ControlMsg { kind, req_id, payload }` เป็น envelope บนสายเพียงตัวเดียว การ encode มีรูปแบบ `[u16 kind | u32 req_id | varint ความยาว | payload]` โดย payload มีขีดจำกัด `MAX_MSG_PAYLOAD` (64 KiB) หากเกินจะคืนค่า error。

`new(kind, req_id, payload)` สร้างข้อความ; `in_namespace(&RangeInclusive<u16>)` ตรวจสอบว่า `kind` อยู่ใน namespace ที่ระบุหรือไม่。

### Namespace

| ค่าคงที่        | ช่วง            | การใช้งาน                                                                     |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | การ handshake ของ session และ negotiation ของ metadata แบบ multipath          |
| `NS_PUNCH`      | 0x0100..=0x01FF | การแลกเปลี่ยน config ของ hole punching และ coordination ของ simultaneous open |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | การเจาะ multi-port ของ Cone NAT                                               |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | การพยากรณ์แบบ step และ port scan ของ Symmetric NAT                            |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP simultaneous open                                                         |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Extension ที่กำหนดเองโดยแอปพลิเคชัน                                           |

### `PeerEndpoint` และ `EndpointKind`

`EndpointKind` มี `Direct`, `Relay`, `Ssh` หรือ `Custom(u8)` ซึ่งแสดงถึง network ระดับล่างที่ใช้ในการเริ่มช่องทางควบคุม `PeerEndpoint { kind, addr }` เก็บ address bytes แบบ opaque โดย `new(kind, addr)`, `direct`, `relay`, `ssh` ใช้ในการสร้าง; ขีดจำกัดของ address คือ `MAX_ENDPOINT_LEN` (1024 bytes)。

### `ControlChannel`

ช่องทางควบคุมที่สร้างแล้วต้อง implement async methods เพียงสี่ตัวเท่านั้น：

- `remote_endpoint()`: address ของอีกฝ่าย。
- `send(&ControlMsg)`: ส่งข้อความหนึ่งตัว。
- `recv()`: รับข้อความถัดไป คืนค่า `Closed` เมื่อช่องทางปิด。
- `close()`: ปิดช่องทาง。

future ที่คืนมาไม่มีการจำกัดด้วย `Send` จึงสามารถใช้ได้โดยตรงกับโมเดล thread-per-core。

### การ encode/decode ของ payload

- `encode_payload_vec(value)`: encode โดยตรงใน heap โดยไม่ต้องใช้ buffer ชั่วคราว。
- `decode_payload::<T>(payload)`: decode payload ทั้งหมด ปฏิเสธ trailing bytes。

### Error

`Error` ครอบคลุม error จากการ encode/decode `Codec`, I/O error `Io`, error ที่กำหนดเอง `Custom`, ช่องทางปิด `Closed`, ความยาวเกิน `TooLarge`, ชนิดข้อความไม่ตรง `UnexpectedKind { expected, got }` และ timeout `Timeout`。
