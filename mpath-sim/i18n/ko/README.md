# 결정론적 네트워크 및 NAT 시뮬레이터

`mpath-sim`은 다중 경로 프로토콜을 순수 메모리 내에서 실행합니다. 가상 클럭이 이산 이벤트를 진행하고, 9개 상태의 NAT 게이트웨이가 매핑과 필터링을 결정하며, 링크는 설정에 따라 지연, 패킷 손실, 속도 제한을 적용합니다. 동일한 코드로 수 분 단위의 WAN 시나리오를 수 밀리초 내에 실행할 수 있으며 결과는 재현 가능합니다.

실제 네트워크 카드에 바인딩되지 않으며 비동기 런타임에도 의존하지 않습니다. `SimWorld`를 통해 노드, 소켓, 링크 및 펀칭 호스트를 노출하여 단위 테스트와 회귀 테스트 케이스에서 직접 구동할 수 있습니다.

## 사용법 및 인터페이스

```rust
//! 결정론적 가상 네트워크에서 핸드셰이크를 완료하고 스트림 하나를 전송하는 예시입니다.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // 고정된 시드로 패킷 손실, 지터 및 타이밍을 완전히 재현할 수 있습니다
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // 가상 소켓을 바인드하고 서버의 공인 주소를 가져옵니다
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 양측의 핸드셰이크가 완료될 때까지 가상 시간을 2 ms씩 진행합니다
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // 스트림 하나를 전송하고 상대방에서 읽은 후, FIN과 함께 종료합니다
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("가상 시간 {:?}에 {} 바이트 수신", world.elapsed(), got.len());
  Ok(())
}
```

전체 코드는 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)에서 확인할 수 있습니다.

### `SimWorld`

`SimWorld::new(seed)`는 복제 가능한 월드 핸들을 생성하며, 동일한 시드와 작업 시퀀스는 동일한 결과를 생성합니다.

- `add_node` / `add_node_with_nat`: 노드 및 NAT 동작을 추가하고 노드 ID를 반환합니다.
- `bind_socket` / `bind_socket_with_mtu`: 노드에 가상 UDP 또는 TCP 소켓을 바인드합니다.
- `node_pub_addr`: NAT 매핑을 거친 노드의 공인 주소를 가져옵니다.
- `set_node_profile` / `set_socket_profile`: 링크 파라미터를 교체합니다.
- `set_blackout` / `set_socket_blackout`: 링크 중단을 시뮬레이션합니다.
- `rebind_nat`: 노드의 공인 IP를 변경하여 로밍 시나리오를 재현합니다.
- `node_stat`: 누적 송수신량, 패킷 손실 및 ECN 카운트를 읽습니다.
- `now` / `elapsed` / `advance_by` / `step`: 가상 시간을 진행합니다.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: 패킷 캡처 및 패킷별 헤더 추적.

### `LinkProfile`

단방향 링크의 물리적 특성과 통신사 특성을 설명하며, 기본값은 20 ms의 깨끗한 링크입니다:

- `prop_delay`, `jitter`: 전파 지연 및 균일 지터.
- `bw_bps`, `queue_byte_cap`: DropTail 병목 대역폭 및 큐 상한.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: 단일 속도 또는 이중 속도 토큰 버킷으로, 패킷을 손실 처리하거나 ECN을 표시할 수 있습니다.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: 독립 패킷 손실 및 Gilbert-Elliott 버스트 패킷 손실.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: 순서 뒤바뀜 및 헤비테일 지연 스파이크.
- `ack_compress_span`: 작은 ACK를 병합합니다.
- `blackout`, `block_udp`, `mtu`: 링크 중단, UDP만 차단, 경로 MTU 블랙홀.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel 능동 큐 관리.
- `tcp_rto`: 신뢰성 있는 TCP 페이로드에서 세그먼트 손실 후의 재전송 대기 시간.

`SimLinkStat`은 각 방향의 송수신 바이트/패킷 수와 무작위, 큐, 토큰 버킷, NAT, MTU, CoDel, 블랙홀 등의 패킷 손실 원인, ECN 표시 및 TCP 재전송 카운트를 집계합니다.

### `SimNat`

`SimNat`은 `NatType`에 따라 라우팅하는 실제 상태 게이트웨이입니다. 원뿔형 NAT의 경우 엔드포인트 무관 매핑을 유지하고, 대칭형 NAT의 경우 목적 튜플에 따라 포트를 할당하며, 엔드포인트 무관, 주소 관련, 포트 관련 인바운드 필터링을 각각 구현합니다. `with_port_range`는 매핑 포트 공간을 좁히거나 넓혀 하드 대칭 시나리오를 만들 수 있습니다.

### 세션 구동

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: 한 쌍의 세션 송수신과 타이머를 진행합니다.
- `drive_flow_li(world, flow_li, step)`: 동일한 병목 노드를 공유하는 여러 `SimFlow` 그룹을 동시에 진행합니다.
- `run_pair(world, future_a, future_b, max_sim_dur)`: 가상 시간상에서 두 future를 동시에 폴링하며, 펀칭 등 비동기 흐름에 적합합니다.

### 펀칭 및 릴레이

`world.host(node_id)`는 `SimPunchHost`를 반환하며 `mpath_punch::PunchHost`를 구현하여 실제 펀칭 전략을 시뮬레이션 노드에서 실행할 수 있게 합니다. `SimControlPair::new(world, ep_a, ep_b, one_way)`는 전파 지연이 있는 제어 채널 한 쌍을 생성하며 `ControlChannel`과 `PunchSignal`을 동시에 구현합니다.

`RelayLink::new(inner, relay_addr, peer_addr, channel)`은 임의의 링크에 4바이트 `ChannelData` 헤더를 추가하고 채널별로 릴레이 트래픽을 다중화합니다. `RelayQueue::push_drop_oldest`와 `PushOutcome`은 유한 큐와 드롭 정책을 제공하며, `ChannelDataHdr`은 헤더 인코딩/디코딩을 담당합니다.

### 패킷 캡처 및 추적

`PcapWriter`는 libpcap 형식으로 기록할 수 있어 Wireshark로 검사하기 편리합니다. `SimPacketTrace`는 전송된 각 패킷의 노드, 패킷 유형, 시퀀스 번호 및 길이를 기록하여 오버헤드와 FEC 비율을 검증하는 데 사용됩니다.

### 관련 crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): 테스트 대상 sans-I/O 세션.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): 링크 및 버퍼 추상화.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT 타입 정의.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): 시뮬레이션 호스트에서 홀 펀칭 전략을 실행합니다.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): 동일한 세션을 실제 런타임에서 구현한 것.
