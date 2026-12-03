# 解耦的控制平面訊息

定義控制平面啟動與信令通道抽象。上層只收發 `ControlMsg` 信封與 `PeerEndpoint` 位址，不必了解 NAT、打洞或資料平面類型；把底層換成 SSH、中繼或自訂傳輸時，協定層程式碼不變。

訊息按 `kind` 所屬命名空間路由，用 `req_id` 關聯請求和回應；承載資料可承載任意 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 類型。

## 使用與介面

```rust
//! 示範兩個記憶體控制通道交換 ControlMsg，並編解碼端點與承載資料。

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

// 無操作 waker：記憶體通道的 future 總是立即就緒
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: 空實作的 vtable 不會解引用 data 指標
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("記憶體通道不會掛起"),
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

  // 任意 mpath-codec 類型都可編碼為控制訊息承載資料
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

`ControlMsg { kind, req_id, payload }` 是唯一的線上信封。編碼為 `[u16 kind | u32 req_id | varint 長度 | payload]`，承載資料上限 `MAX_MSG_PAYLOAD`（64 KiB），超限傳回錯誤。

`new(kind, req_id, payload)` 建構訊息；`in_namespace(&RangeInclusive<u16>)` 判斷 `kind` 是否落在指定命名空間。

### 命名空間

| 常數            | 區間            | 用途                         |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | 會話握手與多路徑中繼資料協商 |
| `NS_PUNCH`      | 0x0100..=0x01FF | 打洞設定交換與同時開啟協調   |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | 錐形 NAT 多埠打洞            |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | 對稱 NAT 步進預測與埠掃描    |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP 同時開啟                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | 應用程式自訂擴充             |

### `PeerEndpoint` 與 `EndpointKind`

`EndpointKind` 為 `Direct`、`Relay`、`Ssh` 或 `Custom(u8)`，表示啟動控制通道的底層網路。`PeerEndpoint { kind, addr }` 儲存不透明位址位元組，`new(kind, addr)`、`direct`、`relay`、`ssh` 用於建構；位址上限 `MAX_ENDPOINT_LEN`（1024 位元組）。

### `ControlChannel`

已建立的控制通道只需實作四個非同步方法：

- `remote_endpoint()`：對端位址。
- `send(&ControlMsg)`：傳送一則訊息。
- `recv()`：接收下一則訊息，通道關閉時傳回 `Closed`。
- `close()`：關閉通道。

傳回的 future 不帶 `Send` 約束，執行緒每核模型可直接使用。

### 承載資料編解碼

- `encode_payload_vec(value)`：直接在堆上編碼，省去臨時緩衝。
- `decode_payload::<T>(payload)`：解碼完整承載資料，拒絕尾隨位元組。

### 錯誤

`Error` 涵蓋編解碼錯誤 `Codec`、I/O 錯誤 `Io`、自訂錯誤 `Custom`、通道關閉 `Closed`、長度超限 `TooLarge`、訊息類型不符 `UnexpectedKind { expected, got }` 與逾時 `Timeout`。
