# NAT 동작 분류 및 STUN 인코딩/디코딩

`mpath-nat`은 I/O가 없는 NAT 판정 라이브러리입니다. STUN 탐지로 얻은 매핑 주소를 9가지 NAT 동작으로 정리하고, 포트 오프셋을 기반으로 대칭 NAT의 예측 가능성과 직접 펀칭 가능 여부를 판단합니다.

같은 crate에서는 RFC 5389 STUN 바인딩 패킷 인코딩/디코딩, NAT-PMP 및 PCP 포트 매핑 패킷 파싱, 그리고 동시 탐지에 재사용할 EWMA와 헤지 지연 계산도 제공합니다.

## 사용법 및 인터페이스

```rust
//! STUN 바인딩 패킷의 인코딩/디코딩과 NAT 동작 분류를 시연합니다.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // 요청을 인코딩한 뒤 다시 읽어 FINGERPRINT과 필드가 일치하는지 검증합니다.
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // 매핑 주소를 담은 응답을 구성하고 디코딩합니다.
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // 관측 결과로 NAT 동작을 판정합니다: 매핑이 변하지 않고 IP/포트 변경 응답을 받지 않은 경우.
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

전체 코드는 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)에서 확인할 수 있습니다.

### `NatType`

RFC 5780 및 예측 가능한 스텝을 갖는 대칭 NAT에 대응하는 9개 값을 가진 열거형입니다:

- `OpenInternet`: 로컬 공인 주소와 매핑 주소가 일치합니다.
- `NoPat`: 공인 IP를 사용하지만 포트가 1:1로 변경됩니다.
- `FullCone`, `Restricted`, `PortRestricted`: 종단과 무관한 매핑을 사용하는 콘형 NAT로, 수신 필터링 조건에서 차이가 있습니다.
- `Symmetric`: 매핑 포트가 목적지 주소에 따라 변하며, 오프셋을 예측할 수 없습니다.
- `SymUdpFirewall`: 기존 송신 기록이 있는 목적지만 허용하며, 매핑 자체는 목적지에 따라 변하지 않습니다.
- `SymmetricEasyInc`, `SymmetricEasyDec`: 포트가 고정된 양/음의 스텝으로 증감하여 예측 가능하며 포트 스프레이에 사용할 수 있습니다.

판정 보조: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. 직렬화에는 `as_u8` / `from_u8`을 사용하며, `Encode` / `Decode`를 구현합니다.

### `NatClassifier`

`NatProbeInput`은 한 번의 탐지에서 나온 모든 원시 관측값을 받습니다:

- `local_addr`: 로컬 바인딩 주소.
- `mapped_primary`: 주 STUN 종단이 보고한 외부 주소.
- `mapped_other`: 같은 로컬 socket으로 두 번째 STUN 종단에 요청하여 얻은 매핑.
- `mapped_stun_li`: 쿼리 순서대로 기록된 여러 독립 STUN 매핑.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780의 IP 변경/포트 변경 응답 패킷 도착 여부.
- `port_sample_li`: 여러 번 순차적으로 바인딩하여 얻은 매핑 포트로, 스텝 추론에 사용됩니다.

`NatClassifier::classify(&input)`는 `NatReport { nat, mapped, stride }`를 반환합니다. `stride`는 추론된 포트 스텝이며, 추론할 수 없으면 0입니다.

### STUN 패킷

`StunReq`는 Binding Request를 나타내며, 필드는 12바이트 `tx_id`, `change_ip`, `change_port`, `add_fingerprint`입니다. `encode_to(&mut buf)`는 패킷을 기록하고 길이를 반환하며, `decode_from(pkt)`는 magic cookie와 FINGERPRINT를 검증합니다. `StunResp`는 `mapped`와 `other` 두 개의 선택적 종단을 담으며, 인코딩/디코딩 인터페이스는 동일합니다.

### 포트 매핑

- `MapRequest` + `MapProtocol`: `encode_natpmp`는 NAT-PMP 요청을 생성하고, `encode_pcp`는 PCP 요청을 생성합니다.
- `decode_natpmp_map` / `decode_pcp_map`: 응답을 파싱하여 `MapLease` 또는 `PcpMapResponse`를 얻습니다.
- `renew_after_sec`: 임대 기간에 따라 갱신 시간을 반환합니다.

### 지연 추정

`EwmaRtt`는 `record_ok(rtt_us)`로 성공 샘플을 누적하고(alpha는 1/4), `record_fail(now_ns)`로 지수 백오프를 통해 냉각에 들어가며, `in_cooldown`으로 아직 냉각 중인지 조회합니다.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)`는 RTT의 p75에 1.5를 곱한 값을 주어진 구간 내로 클램프하여 동시 요청의 헤지 지연으로 사용합니다. 샘플이 없으면 `fallback`을 반환합니다.

### 관련 crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): 바이너리 읽기/쓰기 및 `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): 분류 결과를 사용하여 펀칭 전략을 선택합니다.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9가지 상태의 NAT 게이트웨이를 시뮬레이션합니다.
