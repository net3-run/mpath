[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 解耦的控制面消息

定义控制面启动与信令通道抽象。上层只收发 `ControlMsg` 信封与 `PeerEndpoint` 地址，不必了解 NAT、打洞或数据面类型；把底层换成 SSH、中继或自定义传输时，协议层代码不变。

消息按 `kind` 所属命名空间路由，用 `req_id` 关联请求与响应；负载可承载任意 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 类型。

- [使用与接口](#使用与接口)
  - [`ControlMsg`](#controlmsg)
  - [命名空间](#命名空间)
  - [`PeerEndpoint` 与 `EndpointKind`](#peerendpoint-与-endpointkind)
  - [`ControlChannel`](#controlchannel)
  - [负载编解码](#负载编解码)
  - [错误](#错误)

## 使用与接口

```rust
//! 演示两个内存控制通道交换 ControlMsg，并编解码端点与负载。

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

// 无操作 waker：内存通道的 future 总是立即就绪
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: 空实现的 vtable 不会解引用 data 指针
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("内存通道不会挂起"),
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

  // 任意 mpath-codec 类型都可编码为控制消息负载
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

`ControlMsg { kind, req_id, payload }` 是唯一的线上信封。编码为 `[u16 kind | u32 req_id | varint 长度 | payload]`，负载上限 `MAX_MSG_PAYLOAD`（64 KiB），超限返回错误。

`new(kind, req_id, payload)` 构造消息；`in_namespace(&RangeInclusive<u16>)` 判断 `kind` 是否落在指定命名空间。

### 命名空间

| 常量            | 区间            | 用途                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | 会话握手与多路径元数据协商  |
| `NS_PUNCH`      | 0x0100..=0x01FF | 打洞配置交换与同时打开协调  |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | 锥形 NAT 多端口打洞         |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | 对称 NAT 步进预测与端口扫描 |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP 同时打开                |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | 应用自定义扩展              |

### `PeerEndpoint` 与 `EndpointKind`

`EndpointKind` 为 `Direct`、`Relay`、`Ssh` 或 `Custom(u8)`，表示启动控制通道的底层网络。`PeerEndpoint { kind, addr }` 保存不透明地址字节，`new(kind, addr)`、`direct`、`relay`、`ssh` 用于构造；地址上限 `MAX_ENDPOINT_LEN`（1024 字节）。

### `ControlChannel`

已建立的控制通道只需实现四个异步方法：

- `remote_endpoint()`：对端地址。
- `send(&ControlMsg)`：发送一条消息。
- `recv()`：接收下一条消息，通道关闭时返回 `Closed`。
- `close()`：关闭通道。

返回的 future 不带 `Send` 约束，线程每核模型可直接使用。

### 负载编解码

- `encode_payload_vec(value)`：直接在堆上编码，省去临时缓冲。
- `decode_payload::<T>(payload)`：解码完整负载，拒绝尾随字节。

### 错误

`Error` 覆盖编解码错误 `Codec`、I/O 错误 `Io`、自定义错误 `Custom`、通道关闭 `Closed`、长度超限 `TooLarge`、消息类型不符 `UnexpectedKind { expected, got }` 与超时 `Timeout`。

