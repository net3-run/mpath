단일 머신 Criterion 마이크로 벤치마크(Apple M2 Max(12코어, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 동일 버퍼에서의 seal+open 왕복:

![mpath-obfs 각 알고리즘별 패킷 길이 대역 처리량](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

표의 단위는 `MiB/s`이며, 클수록 좋습니다:

| 알고리즘              |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
