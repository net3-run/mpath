단일 머신 Criterion 마이크로벤치마크(Apple M2 Max(12코어, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 200×60 화면의 VT 파싱 처리량:

![bbb-term 터미널 파싱 각 워크로드 스루풋](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

표 안 단위 `MiB/s`, 높을수록 좋음:

| 워크로드        | 스루풋 |
| --------------- | -----: |
| 반복 SGR        | 1039.1 |
| 순수 ASCII      |  700.3 |
| 혼합 ANSI/UTF-8 |  673.0 |
| 스크롤 플러싱   |  507.5 |
| 순수 CJK        |  315.8 |
| CJK 혼합        |  206.3 |

차이 인코딩 19.7 µs, 차이 디코딩 30.4 µs, ANSI 렌더링 27.5 µs, 키 스트로크 예측 44.2 ns.
