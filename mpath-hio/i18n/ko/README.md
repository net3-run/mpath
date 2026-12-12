# hio 기반 다중 경로 전송 어댑터 레이어

`mpath-hio`는 sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) 세션을 [hio](https://atomgit.com/net3/hio) 런타임에 연결합니다.

reactor 태스크 하나가 세션 상태를 보유하고, 여러 수·송신 태스크가 하위 경로를 구동하며, 스레드 간 호출자는 유한 분할 핸들을 통해 reactor와 통신합니다. 본 crate는 어댑팅만을 수행합니다: 제로-카피 페이지 풀, UDP/TCP 캐리어, 공유 포트 다중화 및 펀칭 호스트. hio의 런타임과 스케줄링은 재구현하지 않습니다.

## 성능 비교

${ ./bench/overview.md }

## 사용 및 인터페이스

```rust
//! hio 런타임에서 이중 링크 UDP 다중 경로 세션을 설정하고 하나의 스트림을 전송하는 예제.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // 서버가 포트 0에 두 개의 UDP 링크를 바인딩하고, accept 이후에야 실제로 포트를 점유
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // 클라이언트가 동일 주소의 두 링크를 바인딩하고, 서버의 실제 주소로 대칭적인 두 경로를 설정
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // 하나의 순차 고속 스트림을 열고, 전송 후 즉시 FIN으로 쓰기 방향을 닫음
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} 바이트 수신", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

전체 코드는 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)를 참조하세요.

### `SlabPage`와 `LocalSlabPool`

`SlabPage`는 스레드 로컬 아레나에서 재사용 가능한 페이지이며, `SLAB_CAP`은 2 KiB입니다. `mpath_link::OwnedBuf`를 구현하고, 헤더 커서로 예약 공간을 기록합니다:

- `clear` / `copy_from` / `try_copy_from`：동일 메모리 블록을 재사용하여 콘텐츠를 다시 씁니다.
- `reserve_head` / `advance` / `unadvance`：링크에서 제자리로 헤더 추가·제거, 페이로드는 이동하지 않습니다.
- `prepare_for_rx` / `prepare_len`：수신 전 길이와 쓰기 가능 구역을 정리합니다.

`LocalSlabPool::new(prealloc)` 은 arena를 사전 할당하고，`take` 는 기본 페이지를 가져오며，`take_for(cap)` 는 `cap` 을 담을 수 있는 최소 크기의 페이지를 가져오고，`SlabPage` 는 `Drop` 시점에 즉시 풀에 반환되며，`trim_idle_rss` 는 유휴 시점에 물리 페이지를 시스템에 반환한다。

### UDP 및 TCP 캐리어

`HioUdpLink`는 조정된 UDP 소켓을 래핑하여 `AsyncLink<SlabPage>`를 구현합니다:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：단일 소켓 또는 순차 포트 풀.
- `bind_reuse_port`：멀티코어 워커가 동일한 포트를 공유하도록 하고, 커널이 플로우별로 분배합니다.
- 생성 시 GSO 및 Linux `UDP_GRO`를 탐지합니다; `with_mtu`로 공지된 패스 MTU를 오버라이드합니다.
- `set_ttl`은 IPv4 TTL 또는 IPv6 홉 수를 설정하고, `set_ecn`은 송출 ECN 마크를 전환합니다.

`TcpLink`는 `[u16_be 길이 | 페이로드]` 프레임 분할 방식을 제공하는 신뢰성 있는 스트림을 구현하며, `LinkCaps::RELIABLE_STREAM`을 선언하고 2바이트 예약 헤더와 제로 카피 `BytesMut`를 통해 버퍼를 지원하여 프레임 단위의 송수신을 가능하게 합니다(또한 `recv_frame_bytes_mut`를 통해 제어 가능한 `BytesMut` 프레임을 직접 추출할 수 있습니다). `connect`는 연결을 생성하고, `connect_reuse`와 `sim_open_reuse`는 TCP 동시 연결을 지원하며, `TcpListener::bind`와 `accept`는 연결을 수락합니다. `TcpError`와 `TcpResult`는 오류를 통합하여 제공합니다.

### `HioMpConn` 및 `HioMpListener`

`HioMpConn`는 단일 세션 연결 핸들이며, 하위 reactor는 닫힐 때까지 계속 실행됩니다:

- `connect(link_li, peer_addr_li, cfg)`：클라이언트 다이얼링, 경로는 `(link, peer_addr)` 쌍으로 수립됩니다.
- `listen(link_li, cfg)`：서버가 바인딩된 링크에서 세션을 생성합니다.
- `from_punched(role, path_li, cfg)`：펀칭으로 얻은 `PunchedPath`를 직접 사용하며, 로컬과 리모트를 1:1로 대응시킵니다.
- `handle()`：크로스-코어 워커의 `&MpShardHandle`을 가져옵니다.
- `local_addr_li()`：하위 링크 바인딩 주소.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：실행 중인 세션에 경로를 핫-애드합니다.
- `path_delivered_li()` / `path_rx_byte_li()`：경로별 acked / RX 바이트 누적.
- `telemetry()`：비보유 텔레메트리 읽기 핸들.
- `into_handle()`：핸들을 소비하여 `MpShardHandle`을 가져와 스레드 간 이동에 사용합니다.

`HioMpListener::plan(addr, port_cnt, cfg)`는 바인딩 계획만 기록하고, `accept` 시 hio 런타임 내에서 포트를 바인딩하여 서버 `HioMpConn<HioUdpLink>`를 반환합니다; `plan_addr_li`는 지정된 주소를 재사용할 수 있습니다.

### 공유 세션 핸들 `MpSessionHandle`

`HioMpConn`과 `MuxSessionHandle` 모두 `Deref`를 통해 `MpSessionHandle`을 재사용하며, 스트림/데이터그램/핸드셰이크/통계 메서드는 한 번만 구현합니다:

- `open_stream` / `send` / `recv`：신뢰성 스트림.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：비신뢰성 데이터그램.
- `close`：그레이풀 종료.
- `wait_established` / `is_established`：핸드셰이크 완료를 대기하거나 조회합니다.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：통계 및 경로 스냅샷.
- `handle()`：`MpShardHandle`을 가져옵니다.

### `MpShardHandle`

크로스-코어 코루틴과 reactor 간 유한 핸들로, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, 데이터그램 수발신 및 `close`를 지원합니다. `Rc<RefCell<_>>` 세션 상태를 reactor 스레드 밖으로 꺼내지 않도록 합니다.

### `HioMpMux` 및 `MuxSessionHandle`

`HioMpMux`는 난화 세션 ID 기준으로 공유 UDP 포트와 하나의 TCP 리스닝 포트를 재사용합니다:

- `new(udp_li, tcp_listener_li)`：단일 스레드 멀티플렉서를 시작합니다.
- `register(key, cfg)`：`ObfsKey`로 세션을 등록하고 `MuxSessionHandle`을 반환합니다.
- `attach_udp_link` / `attach_tcp_link`：로밍 또는 폴백 캐리어를 기존 세션에 연결합니다.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：관리 평면 쿼리.
- `send_punch`：공유 UDP 소켓에서 난화된 펀칭 탐지 패킷을 송출합니다.
- `dial_mux_tcp`：피어 측 공유 TCP 리스닝 포트에 다이얼링하고 인증을 완료합니다.

`MuxSessionHandle`은 `HioMpMux` 내에 등록된 단일 세션 핸들입니다:

- `session_id()`：등록된 세션 번호.
- `path_cnt()`：멀티플렉서를 통해 등록된 현재 경로 수.
- 나머지 스트림/데이터그램/핸드셰이크/통계 메서드는 `Deref`를 통해 `MpSessionHandle`을 재사용합니다.

`mux_driver_cfg`, `mux_runtime_builder`, `tcp_rx_cap`는 서버 측 권장 구성을 제공합니다.

### 펀칭 호스트

`HioPunchHost`는 [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)의 `PunchHost`를 구현하며, UDP 바인딩/포트 풀/TCP 동시 오픈/슬립/클락을 제공하여 펀칭 전략을 실제 소켓에서 직접 실행할 수 있게 합니다.

`ObfsPunchHost::new(key, dir_client)`는 위 구성 위에 [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)를 한 층 더 래핑하여, 모든 펀칭 전략이 난화 링크에서 투명하게 동작하도록 합니다; `new_aead256`은 방향성 AES-256-GCM 키를 사용합니다.

### 관련 crate

- [hio](https://atomgit.com/net3/hio)：하위 완성형 비동기 런타임 및 소켓.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：다중 경로 프로토콜 상태 머신.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：링크 추상화 및 버퍼 트레이트.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：난화 및 AEAD 래핑.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：펀칭 전략 및 조율.

## 성능 평가 상세

${ ./bench/detail.md }
