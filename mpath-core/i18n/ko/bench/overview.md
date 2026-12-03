단일 시스템 Criterion 마이크로벤치마크(Apple M2 Max(12코어, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 데이터 플레인 처리량:

![mpath-core 데이터 플레인 핫 패스 처리량](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

표의 단위는 `GiB/s`이며, 클수록 좋습니다:

| 워크로드                         | 처리량 |
| ------------------------ | ----: |
| 데이터 프레임 헤더 인코딩/디코딩 |  19.93 |
| 1 MiB 4경로 비순차 재조립        |   6.99 |
| 4경로 5% 패킷 손실 SACK 복구     |   0.75 |

단일 작업: 프레임 헤더 인코딩/디코딩 60.8 ns, ACK 인코딩/디코딩 104.0 ns; 1k 패킷 루프백 1.07 ms(패킷당 1.07 µs).
