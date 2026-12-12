# 런타임과 무관한 NAT 펀칭 조정

`mpath-punch`는 NAT 설정 이후 두 경로를 연결하는 역할을 담당합니다. 양측의 NAT 유형과 후보 주소를 교환하고, 직결·콘·대칭·중계 전략 중 하나를 선택한 후 탐지 성공 시 세션에 바로 전달할 수 있는 링크를 제공합니다. UDP를 사용할 수 없는 경우 TCP 동시 연개로 전환할 수도 있습니다.

crate 자체는 소켓이나 클럭을 직접 다루지 않으며, 모든 I/O는 `PunchHost`를 통해, 모든 시그널은 `PunchSignal`로 주입됩니다. 따라서 동일한 전략은 실제 `hio` 런타임의 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)에서, 결정론적 시뮬레이터 [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)에서도 실행할 수 있습니다.

## 사용법 및 인터페이스

```rust
//! 양측의 NAT 유형에 따라 펀칭 전략을 선택하고 탐지 패킷을 검증하는 예시입니다.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // 콘 NAT는 예측 가능한 대칭 NAT에 대해 대칭 측 포트 예측을 사용합니다.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // 탐지 패킷은 고정 32바이트이며, magic과 CRC32 검증을 포함합니다.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // 상대방은 자신의 nonce로 Pong을 회신합니다.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

전체 코드는 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)에서 확인할 수 있습니다.

### 전략 선택

`select_punch_method(local, remote)`는 양측의 `NatType`을 `UdpNatClass`(`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`)로 축약한 후, 결정 테이블을 참조하여 `PunchMethod`를 반환합니다.

- `Direct`: 양측 모두 공용 네트워크에 있어 직접 연결합니다.
- `Cone`: 한쪽이 개방형이거나 양측 모두 콘 유형인 경우입니다.
- `SymToCone`: 콘 유형과 대칭 유형이 조합된 경우입니다.
- `BothEasySym`: 양측 모두 예측 가능한 스텝을 갖는 대칭 NAT인 경우입니다.
- `TcpSimOpen`: UDP 경로 사용 불가 시 호출 측에서 별도로 `TcpPuncher`를 선택하며, 결정 테이블에서는 이 값을 반환하지 않습니다.
- `RelayOnly`: 한쪽 유형을 알 수 없거나 하드 대칭인 경우로, 중계를 통해서만 연결할 수 있습니다.

### `PunchProfile` 및 후보 주소

`PunchProfile`은 `nat`, 예측 스텝 `stride`, 충돌 판정에 사용되는 `nonce`, 그리고 최대 `MAX_CANDIDATE_CNT`개의 `Candidate`를 포함합니다. `Candidate`는 `LinkAddr`, 우선순위, 반사 주소 여부로 구성됩니다. `Encode` / `Decode`를 구현하여 제어 메시지 페이로드에 직접 포함할 수 있습니다.

### `PunchPacket`

고정 32바이트 탐지 패킷은 magic과 버전 다음에 `kind`(`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` 순으로 구성되며, 마지막 4바이트는 CRC32입니다.

- `ping(session_token, sender_nonce, seq)`는 탐지 패킷을 생성합니다.
- `pong(local_nonce)`는 응답 패킷을 생성합니다.
- `encode_to(buf)`는 버퍼에 쓰고 길이를 반환합니다.
- `decode_verify(pkt)`는 길이, magic, 버전 및 CRC32를 검증합니다.

### `PunchCoordinator`

펀칭 한 번을 조정하는 전체 프로세스는 다음과 같습니다.

- `negotiate(signal, local, req_id)`는 `PunchProfile`을 교환하고 `nonce` 크기에 따라 `GlareRole`을 결정하며, 원격 profile, 선택된 방법 및 역할을 반환합니다.
- `run_strategy(peer_key, role, ctx, strategy)`는 백오프, 블랙리스트 및 대칭 펀칭 상호 배제 잠금의 보호 하에 전략을 실행하고 `Vec<PunchedPath>`를 반환합니다.

`resolve_glare`는 결정론적인 동시 발기 판정입니다. `PunchBackoff`는 실패 횟수에 따라 지수적으로 백오프하고, `PunchBlacklist`는 연속 실패 후 상대방을 일시 차단하며, `SymPunchLock`은 동시에 하나의 무거운 대칭 펀칭만 실행되도록 보장합니다.

### 내장 전략

- `ConePuncher`: 후보 주소를 교환한 후 양방향으로 탐지 패킷을 보내며, 콘 NAT에 적합합니다.
- `SymPuncher`: `sym_to_cone()`는 콘 대 대칭 조합에, `both_easy_sym()`은 양측이 예측 가능한 대칭인 경우에 사용됩니다. 내부적으로 `PortSpray`를 이용해 예측 포트 주변에 스프레이를 보냅니다.
- `TcpPuncher`: 동일한 로컬 포트를 재사용하여 TCP 동시 연개를 수행하고 연결을 검증합니다.

이들은 모두 `PunchStrategy`를 구현하며 `method`, `signal_range`, `initiate`, `respond`를 제공하여 `PunchCoordinator`에 의해 호출됩니다.

### `PunchHost` 및 `PunchSignal`

`PunchHost`는 I/O와 클럭을 추상화합니다. 버퍼 할당/회수, UDP 바인딩, 포트 풀 바인딩, TCP 동시 연개, 수면, 현재 시간, 반사 주소 및 TTL 설정을 처리합니다. 실제 구현은 `mpath-hio`의 `HioPunchHost`와 `ObfsPunchHost`에, 시뮬레이션 구현은 `SimPunchHost`에 있습니다.

`PunchSignal`은 `ControlMsg`를 송수신하는 기능만 요구합니다. `CtlPunchSignal`은 임의의 `mpath_ctl::ControlChannel`을 시그널 채널로 변환할 수 있습니다.

### 관련 crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT 유형 및 스텝.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): 제어 메시지 및 시그널 채널.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): 링크 및 주소 추상화.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：실제 socket 호스트.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：결정적 호스트 및 NAT 시뮬레이션.
