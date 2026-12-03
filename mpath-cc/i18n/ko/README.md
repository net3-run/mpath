# 다중 경로 혼잡 제어

각 논리 경로에 I/O, 할당, trait 객체가 없는 혼잡 제어를 제공합니다. 확인, 손실 및 타임아웃 샘플을 입력받아 창, pacing 및 전송 결정을 출력합니다. 시간은 호출자가 `Instant`로 전달하며, 컨트롤러는 타이머를 시작하지 않습니다.

동일한 연결의 여러 경로는 각각 독립적인 인스턴스를 보유합니다. 네 가지 알고리즘은 `match`로 정적 디스패치하며, 실행 중에 제자리에서 전환하고 창, RTT, 전송 중 바이트 및 pacing 상태를 상속할 수 있습니다.

## 성능 비교

${ ./bench/overview.md }

## 사용법 및 인터페이스

```rust
//! 확인 및 손실 샘플 제출, 전송 결정 소비, 혼잡 제어 모드의 제자리 전환을 시연합니다.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // 전송 계층이 경로 확인 샘플을 한 번 보고
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // 스케줄러가 현재 전송 가능 여부와 단일 배치 버스트 상한을 조회
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // 실행 중 모드를 제자리에서 전환하고 창, RTT, 전송 중 바이트 및 pacing 상태를 유지
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // 손실 이벤트가 발생하면 Balanced 창이 감소
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // 다시 전환할 때 슬로 스타트를 다시 시작하는 대신 축소된 창을 상속
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### 생성 및 전환

`Congestion::new(mode, cfg, now)`는 지정된 모드의 컨트롤러를 생성하고, `with_default(cfg, now)`는 `Highspeed`를 사용하며, `new_with_tuning`은 고속 엔진 매개변수를 추가로 지정하고, `from_core`는 기존 `CoreState`에서 복원합니다.

`switch_mode(mode, now)`는 알고리즘을 제자리에서 교체하고 `SwitchEvent`를 반환하며, 여기에는 이전 모드, 새 모드 및 상속된 `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`가 포함됩니다.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core`는 내부 상태를 조회하거나 마이그레이션하는 데 사용됩니다.

### 이벤트 입력

`AckSample`의 필드에는 `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` 및 `delivered_time`이 포함되며, `ack_delay`는 큐 지연에서 차감됩니다. `on_ack`는 단일 확인을 제출하고, `on_ack_with` / `on_ack_rate`는 추가 속도 샘플을 포함할 수 있습니다.

`LossSample`의 `persistent`는 복구 라운드가 지나도 아직 복구되지 않았음을 나타냅니다. `on_loss`는 손실을 제출하고, `on_loss_detail(sample, repeat_loss)`는 `repeat_loss`로 재전송 패킷의 재손실(LADR)을 표시합니다. 복구 쿨다운 기간의 중복 손실은 창을 반복해서 줄이지 않습니다.

`on_timeout(now)`는 전송 중 바이트를 지우고 창을 하한으로 낮춘 후 다시 탐색합니다. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)`는 ECN 혼잡 표시를 처리하고, `refund_spurious_loss(byte)`는 잘못 판정된 손실을 되돌립니다.

### 전송 등록 및 조회

`on_sent(byte)`는 NIC에 전달한 바이트 수를 등록하고, `on_sent_at(byte, now)`는 pacing 계산에 사용할 전송 시각도 함께 기록하며, `on_overhead_at`는 헤더 오버헤드를 포함한 전송량을 등록합니다.

`decision(now)`는 `SendDecision`을 반환합니다:

- `can_send`: 전송 중 바이트가 창보다 작은지 여부입니다.
- `pacing_delay`: 다음 pacing 시간 창이 열릴 때까지 기다려야 하는 시간입니다.
- `cwnd`, `inflight`: 현재 창과 전송 중 바이트입니다.
- `burst_byte_max`: 단일 버스트 상한으로, `min(구성 상한, cwnd)`입니다. `Smooth`는 이를 8 KiB로 더 줄입니다. 호출자는 경로 MTU 및 전송 큐의 남은 공간과도 최솟값을 취해야 합니다.

`pto()`는 재전송 타임아웃 추정치를 반환하며, 샘플이 없으면 1초입니다. `pacing_wait_for(byte, now)`는 지정된 바이트 수를 전송하기까지 기다려야 하는 시간을 반환합니다.

`snapshot()`은 `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` 및 `state`를 포함하는 `CongestionSnapshot`을 반환합니다. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm`은 빠른 접근을 제공합니다.

### 모드

| 모드        | 접근 방식                                                                    | 용도                              |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | 대역폭과 최소 RTT를 추정하고 ProbeBw를 순환하며 ProbeRtt 창 축소 탐색을 수행 | 대용량 파일, 백업                 |
| `Smooth`    | 큐 지연을 목표값에 근접시키고 기준선 RTT를 주기적으로 갱신                   | 백그라운드 업데이트, 동영상, 게임 |
| `Balanced`  | 슬로 스타트, 3차 증가, RFC 9438 손실 시 창 감소(beta = 0.7) 및 복구 쿨다운   | 기본 범용                         |
| `Fixed`     | 고정 창 및 고정 pacing 속도                                                  | 제한된 링크, 결정론적 테스트      |

`Highspeed`는 전달 대역폭, 큐 지연 기울기 및 손실 기울기를 결합해 pacing을 조정합니다. 큐 지연이 10 ms 미만이고 증가하지 않으면 무작위 손실로 처리합니다. 창은 그대로 두고 pacing을 `대역폭 / (1 - 손실률)`로 보상하며 상한은 +25%이고, 실제 손실은 선택적 재전송으로 보완합니다. ISP 토큰 버킷에 의한 속도 제한이 감지되면 실측 속도를 고정하고, 속도 제한이 해제되면 `2x → 4x → 8x` 단계로 탐색합니다.

`Smooth`의 큐 지연은 `rtt - min_rtt - ack_delay`이며, 목표를 초과하지 않고 손실도 악화되지 않으면 창 절반 감소를 건너뜁니다. 기준선 RTT는 60초 창이 지난 후 갱신됩니다. 단일 버스트 상한은 8 KiB로 고정됩니다.

`Fixed`는 확인과 손실이 창에 미치는 영향을 무시하고 통계만 갱신합니다. 새 인스턴스는 구성의 고정 속도를 사용하고, 실행 중에 이 모드로 전환하면 현재 pacing 속도를 그대로 사용합니다.

### 구성

| 필드                 | 기본값       | 의미                         |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000바이트 | 초기 창                      |
| `min_cwnd`           | 2 400바이트  | 창 하한                      |
| `max_cwnd`           | 64 MiB       | 창 상한                      |
| `pacing_gain_ppm`    | 1 000 000    | pacing 게인, 백만분의 1 단위 |
| `burst_byte_max`     | 64 KiB       | 단일 버스트 상한             |
| `target_queue_delay` | 10 ms        | `Smooth`의 목표 큐 지연      |

`Fixed` 모드에서 `pacing_gain_ppm`은 게인이 아니라 고정 pacing 속도를 나타내며, 단위는 초당 바이트입니다. `sanitized()`는 창과 목표 지연을 합리적인 범위로 제한합니다.

### 인코딩/디코딩 및 수치 도구

`CongestionConfig`, `CongestionMode`, `CongestionState` 및 `CongestionSnapshot`은 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)의 `Encode`와 `Decode`를 구현합니다. `Duration`은 마이크로초 단위의 `u64`로 인코딩되고, 모드와 상태는 `u8`로 인코딩됩니다. 정의되지 않은 열거형 값은 오류를 반환합니다. `SendDecision`과 `HighspeedTuning`은 로컬에서만 사용되며 와이어 형식에는 포함되지 않습니다.

`num` 모듈은 `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`를 제공하며, 64비트 고정 소수점 연산을 사용하여 소프트웨어 128비트 나눗셈을 피합니다; `time` 모듈은 `micro`를 제공합니다; `MinMax`는 O(1) 슬라이딩 윈도우 극값 필터입니다. 전달 대역폭을 직접 추정해야 할 때는 `DeliveryRateEstimator`와 `RateSample`, `PktRateState`를 직접 사용할 수 있습니다.

## 성능 평가 세부 정보

${ ./bench/detail.md }
