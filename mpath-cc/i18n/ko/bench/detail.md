평가 시간: 2026-12-01; Apple M2 Max(12코어, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 모드 소요 시간

표 안의 단위는 `ns/op`, 낮을수록 좋다.

| 모드      | 평균 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |

### 평가 방법

각 모드는 먼저 200개 패킷, 40 ms RTT, 1200 바이트 페이로드로 안정 상태까지 예열한 후 ACK 1회, `decision` 1회, `on_sent_at` 1회를 측정한다. 세 모드는 동일한 입력 세트를 공유하여 경로 상태와 샘플 순서로 인한 편차를 방지한다.

### 재현

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
