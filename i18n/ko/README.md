# 멀티패스 멀티캐리어 전송 아키텍처

`mpath` 는 높은 지연시간, 높은 패킷 손실률, 제한된 컴퓨팅 자원을 갖는 크로스플랫폼 노드를 위한 독립형 멀티패스 전송 프로토콜 스택으로, `hio` 완료형/레디형 통합 비동기 드라이버와 제로카피 버퍼 풀을 채택하여, 제어면 연결, NAT 관통 펀칭, 멀티캐리어 수신/전송, 스트림별 혼잡 제어를 플러그인 가능한 crate군으로 해커플링합니다.

## 모듈 경계 및 의존성 토폴로지

```mermaid
flowchart TD
  App["상위 애플리케이션 또는 가상 네트워크"] --> Boot["mpath-boot (듀얼스택 4채널 펀칭, STUN, TCP 동시 열기 및 재사용 부트스트랩)"]
  Msync["msync (멀티패스 증분 동기화 엔진 및 커맨드라인)"] --> Boot
  Bbb["bbb (크로스플랫폼 멀티패스 약망 터미널, 로컬 예측 및 무감각 재연결)"] --> Boot
  Bbb --> BbbTerm["bbb-term (순수 상태머신 VT 파싱, 차이 동기화 및 로컬 예측)"]
  Boot --> Hio["mpath-hio (hio 제로카피 런타임, UDP/TCP 캐리어 및 어셈블리 레이어)"]
  Boot --> Obfs["mpath-obfs (ihash 기반 스트림 오블프리케이션 및 O(1) 세션 디멀티플렉싱)"]
  Boot --> Punch["mpath-punch (듀얼스택 펀칭 전략, DualStackProfile 및 오케스트레이터)"]
  Boot --> PubIp["mpath-pubip (듀얼스택 공용 IP 탐지, BT IPv6 DHT 및 네트워크 리스닝)"]
  Boot --> Ssh["mpath-ssh (네이티브 hio SSHv2 제어 채널)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (멀티소스 DoH 네임리졸루션 및 포이즈닝 방지 필터링)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O 멀티패스 상태머신)"]
  Hio --> Ctl["mpath-ctl (제어 부트스트랩 및 통합 시그널링)"]
  Hio --> Punch
  Hio --> Link["mpath-link (링크 주소 및 AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion 및 멀티스트래티지 정적 열거형)"]

  Sim["mpath-sim (publish=false 이산 네트워크 시뮬레이션 및 재사용 릴레이)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## 제어층 오케스트레이션 및 펀칭 플로우

`mpath-ctl` 은 `mpath-codec` 와 `thiserror` 에만 의존하며, NAT 분류, 펀칭 전략 또는 데이터プレーン과 결합되지 않습니다. 다양한 시그널링은 통합 메시지 엔벨로프 `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` 을 통해 라우팅 공간을 격리합니다:

- `0x0000..=0x00FF`: 세션 초기화 및 멀티패스 메타정보 네고시에이션
- `0x0100..=0x01FF`: 펀칭 능력 프로파일 교환 및 양쪽 충돌 방지 조율
- `0x0200..=0x02FF`: Cone UDP 멀티포트 협업 펀칭 시그널링
- `0x0300..=0x03FF`: 대칭 NAT 포트 예측 및 스윕 펀칭 시그널링
- `0x0400..=0x04FF`: TCP 동시 열기 조율 시그널링
- `0x8000..=0xFFFF`: 상위 비즈니스 커스텀 제어 확장

```mermaid
sequenceDiagram
  participant A as 노드 A (mpath-hio / 시뮬레이션)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as 노드 B

  A->>Ctl: 제어 채널 연결 (SSH stdio / 릴레이 / 직결)
  Ctl-->>B: 양방향 신뢰 제어 채널 확립
  Note over A,B: 폴백 경로 준비 완료, RelayLink를 통해 제로웨이팅 세션 설정 가능

  par Phase 1: 프로파일 교환 및 역할 판정 (0x0100)
    A->>B: PunchProfile (NatType, 후보 주소, local_nonce)
    B->>A: PunchProfile (NatType, 후보 주소, remote_nonce)
  end
  Note over A,B: 양쪽이 동시에 펀칭을 시작하면 local_nonce > remote_nonce 기준으로 상태없이 충돌 방지 교착 해소

  alt 직결 조건 충족
    Note over A,B: 9x9 NAT 매트릭스에 따라 전략 선택 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate 협업 타이밍 시그널링
    B-->>A: PunchStrategy::respond 응답 및 로컬 소켓 바인딩
    A<-->B: 동일 핸들 동시 탐지 및 PunchPacket 검증
    Note over A,B: 제로 fd 전환으로 Vec<PunchedPath>를 mpath-core 멀티패스 집계로 인계
  else 대칭 방화벽 차단 또는 경로 타임아웃 백오프
    Note over A,B: 백오프 및 블랙리스트 보호로 전환, RelayLink 폴백 경로 유지
  end
```

## 비동기 및 제로카피 설계

- 완료형 소유권 전달: `AsyncLink<B: OwnedBuf>` 는 `send_to(dst, buf)` 와 `recv_from(buf)` 를 통해 버퍼 소유권을 원로로 반환하며, `SlabPage` 와 `LocalSlabPool` 을 결합하여 정상 상태 제로 힙 할당을 구현합니다. Linux에서는 `UDP_SEGMENT` 일괄 전송을 자동 활성화하고, Windows 및 macOS에서 무차단 구동이 가능합니다.
- 제어면과 데이터プレーン 분리: `ControlBootstrap` 과 `ControlChannel` 은 초기 시그널링 연결과 비결합 메시지 디스패치만 담당하며, SSH stdio, 릴레이, 커스텀 전송 또는 직결 부트스트랩에 적응합니다.
- 대칭형 플러그인 펀칭: `PunchStrategy<B, H>` 는 능동측 `initiate` 와 수동측 `respond` 를 통합 캡슐화하며, Cone, Sym (EasyTier 84/25 소켓 어레이 및 전주기 LCG 포트 스프레이 포함) 및 TCP 동시 열기 전략을 모두 `mpath-punch` 에 통합했습니다. `DualStackProfile` 은 공용 IPv4, 공용 IPv6, 오버레이/내부 IPv4 (Tailscale / LAN), 오버레이 IPv6의 4개 독립 채널을 동시 경쟁하며, 첫 번째 매칭 시 세션을 수립하고 나머지 채널은 `HioMpPathAdder` 를 통해 온라인 핫 어그리게이션합니다. 경로 MTU는 IPv4 `1340->1472 B` 와 IPv6/오버레이 `1200->1452 B` 계열로 구분 탐지하며, `dont_frag_ok` 보호, `EMSGSIZE` 제로 RTT 상한 축소 및 혼합 스트림 블랙홀 감지를 결합하여 필요 시 단계 하향 재탐지를 수행합니다.
- 비동기 논블로킹 멀티패스 및 스트림별 혼잡 스케줄링: 각 블로킹 경로는 독립 TX 태스크로 비동기 드레인이며, 느린 경로의 헤드 오브 라인 블로킹을 제거합니다. `StreamClass` 는 고처리량 및 VOD 스트림에 `Highspeed` (지연 기울기와 무작위 패킷 손실 해커플링, trTCM 속도 제한 적응형 언락 재탐지)를 배정하고, 백그라운드 동기화 스트림에는 `Smooth` 를 배정하며, ECF/BLEST 이질적 RTT 스케줄링을 결합하여 공용 IP와 로우레이턴시 터널의 혼합 구동 시 리오더블록 트리거를 방지합니다. `RELIABLE_STREAM` 을 선언한 TCP 서브패스는 패킷 수준 재전송과 이차 혼잡 제어를 스킵합니다.

## 네트워크 시뮬레이션 스택 선택 및 내장 프레임워크

Rust에서 일반적인 네트워크 시뮬레이션 스키마 비교는 다음과 같습니다:

| 스키마                   | 동작 원리                                                  | 적용 레이어                              | `hio` 및 전송 상태머신과의 적합성                                                                              |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | 결정론적 가상 시계 및 조합 가능 큐                         | UDP / QUIC 프로토콜 스택                 | 아이디어가 가장 유사하나 `AsyncLink<OwnedBuf>` 및 멀티패스 NAT 매트릭스 원생 미적응                            |
| `turmoil`                | `tokio::net` 인터셉트하여 지연 및 패킷 손실 주입           | Tokio 분산 서비스                        | `tokio` 에 바인딩되어 sans-I/O 및 `hio` 에 부적합                                                              |
| `madsim`                 | Tokio 런타임 교체 및 시계/무작위 소스 하이재킹             | Tokio 클러스터 결정론적 테스트           | `tokio` 에 강바인딩, 중도 런타임 결합도 도입                                                                   |
| `Linkem`                 | Linux `netns` 및 커널 `netem` 가상 NIC                     | Linux 실제 바이너리 블랙박스 부하 테스트 | Linux root 권한 의존, macOS 로컬 밀리세컨드 단위 재현 불가                                                     |
| [mpath-sim](./mpath-sim) | 결정론적 이산 이벤트 시계, `LinkProfile` 및 9상태 가상 NAT | 프로토콜 코어, 펀칭기 및 `hio` 드라이버  | 외부 런타임 의존 제로, 10초 내 밀리세컨드 단위 광역망 패킷 손실, ISP 토큰 버킷 속도 제한 및 NAT 펀칭 재현 지원 |

시뮬레이션 패키지는 `Cargo.toml` 에서 `publish = false` 로 설정되어 있으며, 문제는 우선 [mpath-sim](./mpath-sim)에서 오프라인으로 재현 및 수정한 후, 멀티노드 공용 IP 실측을 수행합니다.

## 모듈 목록

워크스페이스는 17개의 고결합 패키지를 포함하며, 전체적으로 `Arc` / `Mutex` / 원자 변수 제로 및 전체 `ihash` 정적 게이트를 활성화합니다:

### 기본 인터페이스 및 프로토콜 레이어

- [mpath-codec](./mpath-codec): 바이너리 인코더/디코더, `Reader`, `Writer`, `Encode` 및 `Decode` 를 정의합니다.
- [mpath-link](./mpath-link): 런타임 결합 없는 링크 주소 및 능력 비트 모델, 제로카피 비동기 `AsyncLink<B: OwnedBuf>` 를 정의합니다.
- [mpath-ctl](./mpath-ctl): 해커플링된 제어면 연결 및 시그널링 채널 추상, `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` 및 분도메인 `ControlMsg` 를 정의합니다.
- [mpath-doh](./mpath-doh): `hio` 기반 멀티소스 RFC 8484 DoH 리졸버, 국내외 부트스트랩 IP 화이트리스트, 헤지 레이스 및 포이즈닝 필터링 내장.
- [mpath-nat](./mpath-nat): 9상태 `NatType` 모델, RFC 5389 STUN 인코딩/디코딩, `NatClassifier` 및 NAT-PMP (RFC 6886) / PCP (RFC 6887) 상태없는 인코딩/디코딩.
- [mpath-pubip](./mpath-pubip): 듀얼스택 공용 IPv4 / IPv6 탐지, 오버레이 (Tailscale/WireGuard) 주소 트랙 분리기 추출, BT IPv6 메인라인 DHT (BEP 32 / BEP 42) 및 대학 미러 콜드스타트, 크로스플랫폼 디컨넥트 이벤트 리스닝 및 크로스코어 SPSC 캐시.
- [mpath-obfs](./mpath-obfs): 초고속 `ihash` 오블프리케이션 헤더 (20바이트) 및 단일패스 하드웨어 `AES-128/256-GCM` / `AEGIS-128L` AEAD (32바이트) 지원, `O(1)` 세션 디멀티플렉싱 및 `2048` 비트 슬라이딩 윈도우 리플레이 방지 결합.

### 혼잡 제어, 코어, 펀칭 및 런타임 레이어

- [mpath-cc](./mpath-cc): 멀티스트래티지 정적 열거형 혼잡 제어 엔진 (`Congestion` 이 공유 `CoreState` 를 승격, `Highspeed`, `Smooth`, `Balanced`, `Fixed` 전략 및 핫스위치 포함).
- [mpath-core](./mpath-core): 순수 sans-I/O 멀티패스 ARQ 상태 머신으로, 독립적인 패킷 번호 공간, `FlightRing` 고정 길이 링 인플라이트 추적, 슬라이딩 비트맵 `RecvBitmap`, 경로 간 64-bit `SNACK`, `ACK_FREQUENCY` 주파수 감소, `SkipSeq` 리타이어, `RELIABLE_STREAM` 바이패스, 마이크로 중복 테일 패킷 클로닝 및 `on_datagram_bytes` 제로 카피 수신 경로를 제공합니다.
- [mpath-punch](./mpath-punch): 듀얼스택 동시 펀칭 오케스트레이션 및 멀티스트래티지 구현, 내장 `DualStackProfile`, `PunchCoordinator` 및 Cone UDP (`0x0200`), 대칭 NAT 예측 스윕 (`0x0300`), TCP 동시 열기 (`0x0400`) 전략.
- [mpath-hio](./mpath-hio): `hio` 기반 싱글코어 제로카피 비동기 런타임 및 전송 캐리어, `SlabPage`, `LocalSlabPool`, 일괄 수신통신 및 `UDP_SEGMENT` / `ECN_ECT0` 오프로드, 4단계 비트맵 `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` 동적 핫패스 추가 및 죽은 경로 슬롯 회수, `MpShardHandle` 제공.
- [mpath-boot](./mpath-boot): 재사용 가능한 듀얼스택 4채널 펀칭, UDP 레이스, TCP 동시 열기, 핫 어그리게이션 및 로밍 부트스트랩 레이어, `msync` 및 `bbb` 등 상위 도구 직접 접속 지원.
- [mpath-ssh](./mpath-ssh): `hio` 네이티브 구현 비동기 SSHv2 제어プレーン 채널, 외부 `ssh` 프로세스 파생 없이 표준 스트림을 통해 `ControlMsg` 전송.

### 애플리케이션 터미널, 동기화 엔진 및 시뮬레이션 패키지

- [bbb-term](./bbb-term): 런타임 의존 없는 터미널 상태머신 (VT 파서, Screen 그리드 차이 계산, ANSI 증분 렌더링 및 로컬 추측 에코 엔진).
- [bbb](./bbb): 크로스플랫폼 멀티패스 약망 인터랙티브 터미널 및 단일라인 명령 실행 도구, `mpath-boot` 전체 채널 펀칭, `bbb-term` 예측 에코 및 무중단 자동 재연결 결합.
- [msync](./msync): FastCDC 청킹, 범위 서머리 비교, 제로 RTT 증분 직전, `Rc<[ChunkMeta]>` 및 코어당 SPSC `ComputePool`, 적응형 `zstd` 패스스루, SSH 제어 부트스트랩, OS 무작위 고정 멀티포트 풀 및 해커플링 UDP/TCP 병발 기반 멀티패스 고속 증분 동기화 엔진.
- [mpath-sim](./mpath-sim): 결정론적 이산 이벤트 네트워크 시뮬레이션, ISP 토큰 버킷 속도 제한, `ChannelData` 재사용 릴레이 `RelayLink`, 9상태 가상 NAT 및 엔드투엔드 장애 주입 및 NAT 펀칭 테스트 패키지 (`publish = false`).
