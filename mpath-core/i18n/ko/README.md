# 다중 경로 신뢰성 전송 프로토콜

`MpSession`은 I/O를 포함하지 않는 다중 경로 신뢰성 전송 상태 머신입니다: 호출자는 수신된 데이터그램과 `Instant`를 입력하고, 전송 대기 데이터그램을 출력합니다. 핸드셰이크, 경로별 독립 패킷 번호 공간, 경로 간 선택적 재전송, 흐름 스케줄링 및 혼잡 제어는 모두 상태 머신 내에서 수행됩니다.

동일 세션에서는 흐름별 `Control` / `Highspeed` / `Smooth` 전송 채널을 선택할 수 있으며, 각 경로는 고속과 스무스 두 가지 혼잡 제어 채널을 유지합니다. 경로는 추가, 기각, 인계, 재바인딩이 가능하여 다중 NIC, 로밍 및 장애 전환에 사용됩니다.

코어는 비동기 런타임에 의존하지 않습니다. 와이어 포맷은 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)를 재사용하고, 혼잡 알고리즘은 [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)를 재사용하며, 비동기 드라이버는 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)와 [hio](https://atomgit.com/net3/hio)를 참조하십시오.

## 성능

${ ./bench/overview.md }

## 사용 및 인터페이스

```rust
//! 메모리 루프백 큐에서 런타임이 없는 `MpSession` 두 개 페어를 설정하고 데이터를 교환하는 데모입니다.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // 현재 라운드 전송 대기 데이터그램을 추출하여 패킷별로 대측에 전달
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // 서버 측 로컬 포트 사전 설정, 클라이언트 측에서 서버 경로를 능동적으로 추가
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 양측이 Active 상태에 도달할 때까지 왕복 핸드셰이크 수행
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // 고속 순차 흐름을 열고 작성 후 종료
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // 대측 재조립을 구동하고 완전한 청크를 추출
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)`로 세션을 생성합니다. `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu`로 연결 상태를 조회합니다.

데이터 입력은 `on_datagram(path_id, &[u8], now)`와 제로-카피의 `on_datagram_bytes(path_id, Bytes, now)`이며, 반환값은 소모된 바이트 수입니다. 데이터 출력은 `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` 또는 `TxSink`의 `poll_transmit_into`를 사용해 호출자 버퍼풀에 인플레이스로 작성합니다. `next_timer(now)`는 다음 구동이 필요한 시점을 반환합니다.

흐름 인터페이스: `open_stream(class, ordered)`로 흐름을 생성하고, `queue_send` / `queue_send_or_return`으로 작성하며, `finish_stream`으로 전송을 종료합니다. `poll_chunk`로 `Chunk { stream, data, fin }`를 추출하고, `set_stream_class`로 활성 흐름의 채널을 인플레이스로 전환할 수 있습니다.

세션 레벨 비신뢰성 데이터그램은 `max_datagram_payload`, `queue_datagram`, `poll_datagram`으로 처리됩니다.

### 경로 관리

`add_path` / `add_path_with_caps` / `add_path_with_meta`로 경로를 추가하고 경로 번호를 반환합니다. `add_path_with_meta`는 주소 패밀리에 따라 초기 MTU 및 탐측 상한을 선택합니다: IPv4는 1340바이트 시작, 상한 1472, IPv6는 1200바이트 시작, 상한 1452, 거대 프레임 표시는 최대 8972까지 가능합니다. `MAY_FRAGMENT`가 포함된 경우 상향 탐측을 생략합니다. 분할 미지원 시 `on_path_emsgsize`로 RTT 없이 상한을 축소하고, 이어서 평탄 구간과 조기종료 스텝으로 상향 탐측합니다. 소패킷은 정상이고 대패킷이 연속 유실되면 블랙홀로 판단하여 1200으로 하강한 뒤 3초, 8초, 15초, 30초 백오프로 재탐측합니다.

- `add_path_at`는 새로운 링크로 기각된 슬롯을 인플레이스로 인수하며, 라인 패킷 번호 상태를 보존합니다.
- `retire_path` / `retire_stale_path`로 지정된 또는 장기간 무응답 경로를 기각하고, `free_path_slot_cnt`로 회수 가능한 슬롯을 조회합니다.
- `rebind_path`는 주소 변경 후 대측을 재바인딩하고, `find_rebind_path`로 재바인딩 가능한 경로를 조회합니다.
- `on_path_lost`로 경로 손실을 표시하고, `drain_path`로 인플라이트 패킷을 배수한 후 종료합니다.
- `register_peer_addr` / `is_known_peer`로 허용되는 대측 주소를 관리하고, `observed_addr` / `announce_observed_addr`로 NAT 관측 주소를 처리합니다.

### 흐름, 혼잡 및 데이터그램

`StreamClass`는 `Control`(시그널링 및 디렉토리), `Highspeed`(포그라운드 배치), `Smooth`(백그라운드 및 낮은 지연)로 구분됩니다. 스케줄링 순서는 `Control > Highspeed > Smooth`이며, `Smooth`는 스타베이션 방지를 위한 하한을 유지합니다. `set_congestion_mode(mode, now)`로 전체 비신뢰성 경로에 `mpath-cc` 모드를 전환합니다.

`PathState`는 `Probe`, `Active`, `Standby`, `Draining`, `Closed`이며, `is_live`로 트래픽 처리가 가능한지 판단합니다. `CloseReason`은 정상 종료, 타임아웃, 바쁨, 프로토콜 오류, 거부, 버전 불일치, 세션 불일치 등을 구분합니다.

### 관측

`stats()`는 `SessionStats`를 반환하며, 상태, 세션 번호, 경로 수, 활성 경로 수, 윈도우 및 인플라이트 바이트, 전달률 및 페이싱률, 최소 `srtt`, 최대 큐잉 지연, 최악 패킷 손실률, 재전송 패킷 수, 수신 버퍼 및 전송 큐를 포함합니다.

`path_stat_into(&mut Vec<PathStat>)`로 경로별 스냅샷을 채우며, 필드는 `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`를 포함합니다. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte`로 단일 항목 조회를 제공합니다.

### 와이어 포맷 및 FEC

`wire` 모듈은 11바이트 패킷 헤더, 조합 가능한 프레임, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason`, `PacketKind` 등 타입을 내보내며, 세션과 독립적으로 패킷을 구성하거나 검사할 수 있습니다.

`fec` 모듈은 `FecEncoder`, `FecDecoder`, `FecParityFrame`을 내보내며, 세션 외부에서 그룹 전방향 오정정(FEC)을 제공합니다. `MpConfig`의 `fec_group_len`과 `fec_parity_cnt`가 세션 내 기본 비율을 제어합니다.

### 구성

| 필드                               | 기본값         | 의미                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | 초기 및 상한 MTU           |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | 세션 윈도우                |
| `path_max`                         | 32             | 경로 상한                  |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | 지연 및 저주파 ACK         |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | 킵얼리브 및 유휴 타임아웃  |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC 그룹 및 패리티 패킷 수 |
| `cc`                               | 기본           | 경로 혼잡 제어 구성        |

## 성능 평가 상세

${ ./bench/detail.md }
