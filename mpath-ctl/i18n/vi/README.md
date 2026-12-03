# Thông điệp mặt phẳng điều khiển tách rời

Định nghĩa abstraction cho kênh khởi động và kênh báo hiệu của mặt phẳng điều khiển. Tầng trên chỉ gửi và nhận phong bì `ControlMsg` và địa chỉ `PeerEndpoint`, không cần biết NAT, đục lỗ hay loại mặt phẳng dữ liệu; khi thay lớp dưới bằng SSH, relay hoặc transport tùy chỉnh, mã tầng giao thức không thay đổi.

Thông điệp được định tuyến theo namespace mà `kind` thuộc về, dùng `req_id` để liên kết yêu cầu với phản hồi; payload có thể mang bất kỳ kiểu [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) nào.

## Sử dụng và giao diện

```rust
//! Minh họa hai kênh điều khiển trong bộ nhớ trao đổi ControlMsg, đồng thời mã hóa/giải mã endpoint và payload.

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

// waker no-op: future của kênh trong bộ nhớ luôn sẵn sàng ngay lập tức
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: vtable của triển khai rỗng sẽ không dereference con trỏ data
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("Kênh trong bộ nhớ sẽ không bị treo"),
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

  // Mọi kiểu mpath-codec đều có thể được mã hóa thành payload của thông điệp điều khiển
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

`ControlMsg { kind, req_id, payload }` là phong bì duy nhất trên đường truyền. Được mã hóa thành `[u16 kind | u32 req_id | varint độ dài | payload]`, payload tối đa `MAX_MSG_PAYLOAD` (64 KiB), vượt quá giới hạn sẽ trả về lỗi.

`new(kind, req_id, payload)` tạo thông điệp; `in_namespace(&RangeInclusive<u16>)` kiểm tra `kind` có thuộc namespace được chỉ định hay không.

### Namespace

| Hằng số         | Khoảng          | Mục đích                                          |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | Bắt tay phiên và thương lượng metadata đa đường   |
| `NS_PUNCH`      | 0x0100..=0x01FF | Trao đổi cấu hình đục lỗ và phối hợp mở đồng thời |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | Đục lỗ đa cổng cho NAT hình nón                   |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | Dự đoán bước nhảy và quét cổng cho NAT đối xứng   |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | Mở đồng thời TCP                                  |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | Phần mở rộng tùy chỉnh của ứng dụng               |

### `PeerEndpoint` và `EndpointKind`

`EndpointKind` là `Direct`, `Relay`, `Ssh` hoặc `Custom(u8)`, biểu thị mạng lớp dưới dùng để khởi tạo kênh điều khiển. `PeerEndpoint { kind, addr }` lưu byte địa chỉ opaque, `new(kind, addr)`, `direct`, `relay`, `ssh` dùng để khởi tạo; địa chỉ tối đa `MAX_ENDPOINT_LEN` (1024 byte).

### `ControlChannel`

Kênh điều khiển đã thiết lập chỉ cần triển khai bốn phương thức bất đồng bộ:

- `remote_endpoint()`: Địa chỉ peer.
- `send(&ControlMsg)`: Gửi một thông điệp.
- `recv()`: Nhận thông điệp tiếp theo, trả về `Closed` khi kênh đóng.
- `close()`: Đóng kênh.

Future trả về không mang ràng buộc `Send`, mô hình thread-per-core có thể dùng trực tiếp.

### Mã hóa và giải mã payload

- `encode_payload_vec(value)`: Mã hóa trực tiếp trên heap, loại bỏ bộ đệm tạm thời.
- `decode_payload::<T>(payload)`: Giải mã toàn bộ payload, từ chối các byte thừa ở cuối.

### Lỗi

`Error` bao gồm lỗi mã hóa/giải mã `Codec`, lỗi I/O `Io`, lỗi tùy chỉnh `Custom`, kênh đóng `Closed`, vượt quá độ dài `TooLarge`, loại thông điệp không khớp `UnexpectedKind { expected, got }` và hết thời gian chờ `Timeout`.
