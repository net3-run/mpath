# ຂໍ້ຄວາມຂອງລະດັບຄວບຄຸມທີ່ແຍກສ່ວນ

ກຳນົດນາມມະທັມສຳລັບການເລີ່ຕົ້ນລະດັບຄວບຄຸມແລະຊ່ອງທາງສັນຍານ. ຊັ້ນເທິງພຽງແຕ່ສົ່ງແລະຮັບຫໍ່ຂໍ້ຄວາມ `ControlMsg` ກັບທີ່ຢູ່ `PeerEndpoint`, ໂດຍບໍ່ຈຳເປັນຕ້ອງຮູ້ກ່ຽວກັບ NAT, ການເຈາະຮູ ຫຼື ປະເພດລະດັບຂໍ້ມູນ; ເມື່ອປ່ຽນຊັ້ນລຸ່ມໄປໃຊ້ SSH, ຕົວຖ່າຍທອດ ຫຼື ການຂົນສົ່ງທີ່ກຳນົດເອງ, ໂຄ້ດລະດັບໂປຣໂຕຄໍຈະບໍ່ປ່ຽນແປງ.

ຂໍ້ຄວາມຖືກຈັດເສັ້ນທາງຕາມເນເມສເປດທີ່ `kind` ສັງກັດ, ໃຊ້ `req_id` ເຊື່ອມໂຍງຄຳຮ້ອງກັບຄຳຕອບ; ຂໍ້ມູນນຳບັນທຸກສາມາດບັນຈຸປະເພດ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ໃດກໍໄດ້.

## ການນຳໃຊ້ແລະອິນເຕີເຟດ

```rust
//! ສາທິດຊ່ອງທາງຄວບຄຸມໃນຫນ່ວຍຄວາມຈຳສອງຊ່ອງແລກປ່ຽນ ControlMsg ພ້ອມເຂົ້າລະຫັດແລະຖອດລະຫັດຈຸດປາຍທາງແລະຂໍ້ມູນນຳບັນທຸກ.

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

// waker ແບບບໍ່ເຮັດຫຍັງ: future ຂອງຊ່ອງທາງໃນຫນ່ວຍຄວາມຈຳພ້ອມທັນທີສະເໝີ
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // ຄວາມປອດໄພ: vtable ຂອງການປະຕິບັດເປົ່າຈະບໍ່ຖອດການອ້າງອີງພຽນເຕີ data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("ຊ່ອງທາງໃນຫນ່ວຍຄວາມຈຳຈະບໍ່ຖືກໂຈະ"),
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

  // ປະເພດ mpath-codec ໃດກໍໄດ້ສາມາດເຂົ້າລະຫັດເປັນຂໍ້ມູນນຳບັນທຸກຂອງຂໍ້ຄວາມຄວບຄຸມ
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

`ControlMsg { kind, req_id, payload }` ເປັນຫໍ່ຂໍ້ຄວາມດຽວທີ່ສົ່ງໃນເຄືອຂ່າຍ. ເຂົ້າລະຫັດເປັນ `[u16 kind | u32 req_id | varint ຄວາມຍາວ | payload]`, ຂີດຈຳກັດຂອງຂໍ້ມູນນຳບັນທຸກແມ່ນ `MAX_MSG_PAYLOAD` (64 KiB), ຖ້າເກີນຂີດຈຳກັດຈະສົ່ງຄືນຂໍ້ຜິດພາດ.

`new(kind, req_id, payload)` ສ້າງຂໍ້ຄວາມ; `in_namespace(&RangeInclusive<u16>)` ກວດສອບວ່າ `kind` ຢູ່ໃນເນເມສເປດທີ່ລະບຸຫຼືບໍ່.

### ເນເມສເປດ

| ຄ່າຄົງທີ່       | ຊ່ວງ            | ຈຸດປະສົງ                                                      |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | ການຈັບມືຂອງເ຋ສຊັນແລະການເຈລະຈາຂໍ້ມູນເມຕາຫຼາຍເສັ້ນທາງ           |
| `NS_PUNCH`      | 0x0100..=0x01FF | ການແລກປ່ຽນການຕັ້ງຄ່າການເຈາະຮູແລະການປະສານງານການເປີດພ້ອມກັນ     |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | ການເຈາະຮູຫຼາຍພອດຂອງ NAT ແບບກະບວຍ                              |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | ການຄາດຄະເນການເພີ່ມຂຶ້ນເປັນຂັ້ນແລະການສະແກນພອດຂອງ NAT ແບບສົມມາດ |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | ການເປີດ TCP ພ້ອມກັນ                                           |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | ສ່ວນຂະຫຍາຍທີ່ແອັບພລິເຄຊັນກຳນົດເອງ                             |

### `PeerEndpoint` ແລະ `EndpointKind`

`EndpointKind` ເປັນ `Direct`, `Relay`, `Ssh` ຫຼື `Custom(u8)`, ແທນເຄືອຂ່າຍຊັ້ນລຸ່ມທີ່ໃຊ້ເລີ່ຕົ້ນຊ່ອງທາງຄວບຄຸມ. `PeerEndpoint { kind, addr }` ເກັບໄບຕ໌ຂອງທີ່ຢູ່ແບບບໍ່ໂປ່ງໃສ, `new(kind, addr)`, `direct`, `relay`, `ssh` ໃຊ້ສຳລັບການສ້າງ; ທີ່ຢູ່ມີຂີດຈຳກັດ `MAX_ENDPOINT_LEN` (1024 ໄບຕ໌).

### `ControlChannel`

ຊ່ອງທາງຄວບຄຸມທີ່ສ້າງຕັ້ງແລ້ວພຽງແຕ່ຕ້ອງປະຕິບັດສີ່ເມທອດແບບ async:

- `remote_endpoint()`: ທີ່ຢູ່ຂອງປາຍທາງ.
- `send(&ControlMsg)`: ສົ່ງຂໍ້ຄວາມຫນຶ່ງລາຍການ.
- `recv()`: ຮັບຂໍ້ຄວາມຖັດໄປ, ສົ່ງຄືນ `Closed` ເມື່ອຊ່ອງທາງຖືກປິດ.
- `close()`: ປິດຊ່ອງທາງ.

future ທີ່ສົ່ງຄືນບໍ່ມີຂໍ້ຈຳກັດ `Send`, ຈຶ່ງສາມາດໃຊ້ໄດ້ໂດຍກົງກັບແບບຈຳລອງເທຣດຕໍ່ຄໍ.

### ການເຂົ້າລະຫັດແລະຖອດລະຫັດຂໍ້ມູນນຳບັນທຸກ

- `encode_payload_vec(value)`: ເຂົ້າລະຫັດໂດຍກົງໃນ heap, ຊ່ວຍຫຼີກເວັ້ນບັຟເຟີຊົ່ວຄາວ.
- `decode_payload::<T>(payload)`: ຖອດລະຫັດຂໍ້ມູນນຳບັນທຸກທັງໝົດ, ປະຕິເສດໄບຕ໌ທີ່ຕາມທ້າຍ.

### ຂໍ້ຜິດພາດ

`Error` ຄຸມຄອງຂໍ້ຜິດພາດດ້ານການເຂົ້າລະຫັດແລະຖອດລະຫັດ `Codec`, ຂໍ້ຜິດພາດ I/O `Io`, ຂໍ້ຜິດພາດທີ່ກຳນົດເອງ `Custom`, ການປິດຊ່ອງທາງ `Closed`, ຄວາມຍາວເກີນຂີດຈຳກັດ `TooLarge`, ປະເພດຂໍ້ຄວາມບໍ່ກົງກັນ `UnexpectedKind { expected, got }` ແລະການໝົດເວລາ `Timeout`.
