단일 인스턴스 Criterion 마이크روب벤치마크（Apple M2 Max（12코어, 64 GiB）, macOS arm64, `rustc 1.102.0-nightly`）. 각 샘플은 ACK 큐 삽입 1회, 송신 결정 1회, 송신 타임스탬프 1회를 완료합니다:

![mpath-cc 각 혼잡 제어 모드별 단일 결정 소요 시간](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

표 내 단위 `ns/op`, 작을수록 좋습니다:

| 모드      | 평균 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
