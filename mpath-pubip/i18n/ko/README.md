# 이중 스택 공용 IP 주소 및 네트워크 토폴로지 탐지

`mpath-pubip`는 다중 경로 NAT 트래버설을 위해 비동기 이중 스택 공용 IPv4/IPv6 탐지, 다중 소스 STUN 동작 분류, BitTorrent IPv6 Mainline DHT 콜드 스타트, 크로스 플랫폼 연결 끊김 재연결 감시를 제공합니다.

물리적 네트워크 인터페이스의 공용 IP 주소, 오버레이 네트워크 가상 주소, 로컬 네트워크 사설 주소를 분리합니다. 공용 IP 주소 발견은 서로 다른 ASN의 여러 제공업체가 과반수 합의 투표를 수행하여 단일 노드의 위조를 방지하며, 오버레이 네트워크는 Tailscale/WireGuard/ZeroTier를 자동 식별하고 `docker`, `clash`, `198.18.0.0/15`는 제외합니다.

## 사용법 및 인터페이스

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 백그라운드 공용 IP 주소 및 시스템 네트워크 변경 감시 서비스 시작
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // 최초 이중 스택 STUN 및 BT DHT 탐지가 과반수 합의에 도달할 때까지 대기
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

`hio` 이벤트 루프에서 실행되는 이중 스택 탐지 및 활성 유지 서비스:

- IPv4와 IPv6를 각각 병렬로 탐지하며, 단일 스택 사용 불가 시 서로를 차단하지 않습니다.
- EWMA RTT 및 지수 냉각을 기반으로 한 헤지 레이서로, 제공업체별 그룹화 투표(`ConsensusTally`)를 수행합니다.
- `PlatformNetMonitor`(Linux `AF_NETLINK`, macOS `PF_ROUTE` 및 크로스 플랫폼 폴링 폴백)를 통합하여, 네트워크 인터페이스 또는 라우팅 변경 후 디바운스 윈도우를 거쳐 새로고침을 트리거합니다.

### `DhtProber` 및 미러 콜드 스타트

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh)를 통해 Alibaba, Tencent 등의 DoH에서 BitTorrent 루트 노드 AAAA 레코드를 우선 조회하고, `"want": ["n4", "n6"]`가 포함된 BEP 32/BEP 42 요청을 전송합니다. 필요한 경우 Tsinghua TUNA, 중국과기대 미러의 Ubuntu 공식 `.torrent`를 가져와 IPv6 Tracker 및 BT `PORT` 패킷을 통해 로컬 저지연 DHT 네트워크를 콜드 스타트합니다.

### 스냅샷 읽기 및 크로스 코어 복제

`current`는 스레드 로컬, 제로 할당의 최신 스냅샷 읽기를 제공합니다.

`replica_channel()`은 SPSC 채널을 생성합니다. `add_replica_tx(tx)`는 송신 측을 서비스에 연결하고 즉시 현재 스냅샷을 푸시합니다. `spawn_replica_listener(rx)`는 워커 코어에서 미러 리스너를 시작하여, 상호 배제 잠금이나 원자 변수 없이 공용 엔드포인트를 공유합니다.

`trigger_refresh()`는 백그라운드에서 즉시 탐지를 한 번 실행하도록 요청합니다.

## 기능 스위치

기본적으로 무거운 종속성은 활성화되지 않아 `bbb`와 핵심 `msync`는 TLS 없이 경량 크기를 유지합니다:

- `doh`: RFC 8484 DoH 파싱, [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) 및 `hio`의 TLS/요청 스택 도입
- `dht`: BitTorrent Mainline DHT 인코딩/디코딩, `doh`와 결합 시 온라인 탐지 가능
- `mirror`: IPv6 DHT 미러 콜드 스타트, `doh`와 `dht`를 암묵적으로 포함
- `netmon`: Linux `AF_NETLINK`/macOS `PF_ROUTE` 네이티브 네트워크 이벤트 감시, 비활성 시 폴링으로 폴백
- `full`: 위 모든 기능 포함

STUN 리플렉션, 로컬 네트워크 카드 스캔, 합의 투표 및 구성 유형은 항상 사용할 수 있습니다.
