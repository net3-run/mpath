# 듀얼 스택 홀 펀칭 및 멀티패스 부트스트래핑

`mpath-boot`는 멀티패스 애플리케이션의 연결 수립 흐름을 독립적인 부트스트래핑 계층으로 분리합니다: STUN 리플렉션, 공용망과 오버레이/내부망 4개 채널의 동시 홀 펀칭, UDP 레이싱, TCP 동시 열기, 네트워크 단절 후 포트 전환 로밍을 [msync](https://atomgit.com/net3/mpath/tree/main/msync)와 [bbb](https://atomgit.com/net3/mpath/tree/main/bbb)가 공유하도록 합니다.

하위 계층에서는 [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 및 [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)를 사용합니다.

클라이언트는 RFC 8305에 따라 동시 폴백을 수행합니다: UDP 홀 펀칭이 시작된 후 200 ms가 지나면 모든 TCP 후보에 동시에 다이얼하며, 먼저 성공한 쪽이 승리합니다. UDP가 차단된 경우에는 전체 홀 펀칭 윈도를 끝까지 기다리지 않습니다. 후보 프로필은 먼저 로컬 인터페이스를 스캔하고, 공인 IPv6 또는 ULA IPv6가 없으면 v6 STUN을 건너뜁니다.

## 사용 및 인터페이스

```rust
//! 공유 포트 뷰, 듀얼 스택 후보 프로필, 평문/난독화 캐리어를 구성하는 방법을 보여줍니다.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // 공유되는 4개 레인 UDP 포트 및 TCP 리스닝 포트를 집계합니다.
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // 피어에게 보이는 IP를 기준으로 홀 펀칭 후보 프로필을 구성하고 UDP/TCP 주소 목록을 추출합니다.
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // 이후 연결 수립 시 선택할 수 있는 제로 구성 평문 또는 난독화 캐리어
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### 전송 캐리어

- `PlainCarrier`: `HioLink`의 평문 UDP/TCP 전송을 직접 사용합니다.
- `ObfsCarrier`: 각 UDP/TCP 하위 경로에 `ObfsLink`를 씌워 공유 포트 디멀티플렉싱에 맞춥니다.
- `AeadCarrier`: 방향성 AES-256-GCM 캐리어로, 두 개의 키 스케줄 세트는 한 번만 확장되고 `Rc`를 통해 모든 홀 펀칭 소켓에 공유됩니다.

### 포트 풀과 후보 프로필

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: 공용망과 오버레이망의 v4/v6 동시 채널을 바인딩하고 STUN 리플렉션을 완료합니다.
- `SharedBootPool`: 데몬 프로세스의 STUN 매핑, 로컬 네트워크 인터페이스 뷰, 리스닝 포트를 캐시합니다. `fetch_refresh` / `apply_refresh`는 잠금 없는 백그라운드 증분 리프레시를 지원합니다.
- 게이트웨이 포트 매핑: 시작과 동시에 기본 게이트웨이를 탐지하고, RFC 6886 NAT-PMP / RFC 6887 PCP에 따라 UDP/TCP 리스를 요청하며, 백그라운드에서 리스 기간에 맞춰 갱신하고 소멸 시 해제합니다. 각 요청에는 짧은 타임아웃이 설정되며, 게이트웨이가 없거나 CI 환경인 경우에도 부트스트래핑을 차단하지 않습니다.

### 연결 수립, 재사용 및 로밍

- `boot_client_p2p` / `boot_server_p2p`: 단일 세션 P2P 듀얼 스택 연결 수립과 백그라운드 홀 펀칭 핫 어그리게이션.
- `boot_mux_client` / `mux_daemon_spray`: 공유 데몬 포트에서의 다중 세션 난독화 연결 수립, 대칭 NAT 협조 스프레이, TCP 동시 열기(`obfs_tcp_sim_open`).
- `roam_obfs_udp`: 네트워크 전환 후 새 UDP 포트로 기존 멀티패스 세션을 프로브하고 마이그레이션합니다.
