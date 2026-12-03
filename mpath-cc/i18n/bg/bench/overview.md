Едномашинен Criterion микробенчмарк (Apple M2 Max (12 ядра, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Всяка проба завършва с едно добавяне на ACK в опашката, едно решение за изпращане и един timestamp за изпращане:

![Време за едно решение в mpath-cc при различните режими на задръстване](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Единицата в таблицата е `ns/op`; по-малко е по-добре:

| Режим     | Средно |
| --------- | ---: |
| Highspeed |   83.1 |
| Smooth    |   54.5 |
| Balanced  |   45.2 |
