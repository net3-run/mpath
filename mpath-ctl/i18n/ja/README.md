# 疎結合なコントロールプレーンメッセージ

コントロールプレーンのブートストラップとシグナリングチャネルの抽象化を定義する。上位層は `ControlMsg` エンベロープと `PeerEndpoint` アドレスを送受信するだけでよく、NAT、ホールパンチ、データプレーンの種類を知る必要はない。基盤を SSH、リレー、カスタムトランスポートに置き換えても、プロトコル層のコードは変わらない。

メッセージは `kind` が属する名前空間に基づいてルーティングされ、`req_id` でリクエストとレスポンスを関連付ける。ペイロードには任意の [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 型を格納できる。

## 使用方法とインターフェース

```rust
//! 2 つのインメモリ制御チャネルで ControlMsg を交換し、エンドポイントとペイロードをエンコード・デコードするデモ。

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

// 何もしない waker：インメモリチャネルの future は常に即座に準備完了になる
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: 空実装の vtable は data ポインタを逆参照しない
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("インメモリチャネルはペンディングにならない"),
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

  // 任意の mpath-codec 型を制御メッセージのペイロードとしてエンコードできる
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

`ControlMsg { kind, req_id, payload }` は通信で使われる唯一のエンベロープである。エンコード形式は `[u16 kind | u32 req_id | varint 長さ | payload]` で、ペイロードの上限は `MAX_MSG_PAYLOAD`（64 KiB）であり、これを超えるとエラーを返す。

`new(kind, req_id, payload)` はメッセージを構築し、`in_namespace(&RangeInclusive<u16>)` は `kind` が指定した名前空間内にあるかを判定する。

### 名前空間

| 定数            | 範囲            | 用途                                                             |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | セッションハンドシェイクとマルチパスメタデータのネゴシエーション |
| `NS_PUNCH`      | 0x0100..=0x01FF | ホールパンチ設定の交換と同時オープンの調整                       |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | コーン NAT におけるマルチポートホールパンチ                      |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | シンメトリック NAT のステップ予測とポートスキャン                |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP 同時オープン                                                 |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | アプリケーション固有のカスタム拡張                               |

### `PeerEndpoint` と `EndpointKind`

`EndpointKind` は `Direct`、`Relay`、`Ssh`、または `Custom(u8)` で、制御チャネルをブートストラップする基盤ネットワークを表す。`PeerEndpoint { kind, addr }` は不透明なアドレスバイト列を保持し、`new(kind, addr)`、`direct`、`relay`、`ssh` で構築する。アドレスの上限は `MAX_ENDPOINT_LEN`（1024 バイト）。

### `ControlChannel`

確立された制御チャネルは、次の 4 つの非同期メソッドを実装するだけでよい：

- `remote_endpoint()`：リモートピアのアドレス。
- `send(&ControlMsg)`：メッセージを 1 件送信する。
- `recv()`：次のメッセージを受信し、チャネルが閉じると `Closed` を返す。
- `close()`：チャネルを閉じる。

返される future には `Send` バウンドが付かないため、スレッドパーコアモデルでそのまま使用できる。

### ペイロードのエンコード・デコード

- `encode_payload_vec(value)`：ヒープ上で直接エンコードし、一時バッファを不要にする。
- `decode_payload::<T>(payload)`：ペイロード全体をデコードし、末尾の余剰バイトを拒否する。

### エラー

`Error` は、エンコード・デコードエラー `Codec`、I/O エラー `Io`、カスタムエラー `Custom`、チャネルのクローズ `Closed`、長さ制限超過 `TooLarge`、メッセージ種別の不一致 `UnexpectedKind { expected, got }`、およびタイムアウト `Timeout` をカバーする。
