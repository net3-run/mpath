# 분리된 제어 평면 메시지

제어 평면 시작 및 시그널링 채널 추상을 정의한다. 상위 계층은 `ControlMsg` 엔벨롭과 `PeerEndpoint` 주소만 송수신하며 NAT, 펀칭 또는 데이터 평면 타입을 알 필요가 없다. 저층을 SSH, 릴레이 또는 사용자 정의 전송으로 교체해도 프로토콜 계층 코드는 변경되지 않는다.

메시지는 `kind`가 속한 네임스페이스로 라우팅되며, `req_id`로 요청과 응답을 연관시킨다. 페이로드는 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)의 모든 타입을 담을 수 있다.

## 사용과 인터페이스

```rust
//! 두 개의 메모리 제어 채널이 ControlMsg를 주고받는 것을 시연하고, 엔드포인트와 페이로드를 인코딩/디코딩한다.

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

// no-op waker: 메모리 채널의 future는 항상 즉시 준비됨
fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: 빈 구현의 vtable은 data 포인터를 디레퍼런스하지 않음
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => unreachable!("메모리 채널은 블로킹되지 않음"),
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

  // 모든 mpath-codec 타입은 제어 메시지 페이로드로 인코딩 가능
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

`ControlMsg { kind, req_id, payload }`가 유일한 온라인 엔벨롭이다. `[u16 kind | u32 req_id | varint 길이 | payload]`로 인코딩하며, 페이로드 상한은 `MAX_MSG_PAYLOAD`(64 KiB)이고 초과 시 에러를 반환한다.

`new(kind, req_id, payload)`로 메시지를 생성하고, `in_namespace(&RangeInclusive<u16>)`로 `kind`가 지정된 네임스페이스에 속하는지 판별한다.

### 네임스페이스

| 상수            | 범위            | 용도                                        |
| --------------- | --------------- | --------------------------- |
| `NS_SESSION`    | 0x0000..=0x00FF | 세션 핸드셰이크 및 멀티패스 메타데이터 협상 |
| `NS_PUNCH`      | 0x0100..=0x01FF | 펀칭 구성 교환 및 동시 오픈 조정            |
| `NS_PUNCH_CONE` | 0x0200..=0x02FF | 콘 NAT 멀티포트 펀칭                        |
| `NS_PUNCH_SYM`  | 0x0300..=0x03FF | 대칭 NAT 스텝 예측 및 포트 스캔             |
| `NS_PUNCH_TCP`  | 0x0400..=0x04FF | TCP 동시 오픈                               |
| `NS_CUSTOM`     | 0x8000..=0xFFFF | 응용 사용자 정의 확장                       |

### `PeerEndpoint`와 `EndpointKind`

`EndpointKind`는 `Direct`, `Relay`, `Ssh`, 또는 `Custom(u8)`이며, 제어 채널을 시작하는 저층 네트워크를 나타낸다. `PeerEndpoint { kind, addr }`는 불투명한 주소 바이트를 저장하며, `new(kind, addr)`, `direct`, `relay`, `ssh`를 생성에 사용한다. 주소 상한은 `MAX_ENDPOINT_LEN`(1024 바이트).

### `ControlChannel`

이미 확립된 제어 채널은 네 개의 비동기 메서드만 구현하면 된다:

- `remote_endpoint()`: 원격 엔드포인트 주소.
- `send(&ControlMsg)`: 메시지를 하나 전송.
- `recv()`: 다음 메시지를 수신하며, 채널이 닫히면 `Closed` 반환.
- `close()`: 채널을 닫음.

반환되는 future는 `Send` 제약이 없어 스레드당 코어 모델에서 그대로 사용 가능.

### 페이로드 인코딩/디코딩

- `encode_payload_vec(value)`: 힙에서 직접 인코딩하여 임시 버퍼를 생략.
- `decode_payload::<T>(payload)`: 전체 페이로드를 디코딩하며, 후행 바이트를 거부.

### 에러

`Error`는 인코딩/디코딩 에러 `Codec`, I/O 에러 `Io`, 사용자 정의 에러 `Custom`, 채널 닫힘 `Closed`, 길이 초과 `TooLarge`, 메시지 타입 불일치 `UnexpectedKind { expected, got }`, 타임아웃 `Timeout`을 커버한다.
