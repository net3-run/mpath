Standalone Criterion-mikrobenchmark (Apple M2 Max (12 kerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-parsegennemløb for 200×60-skærm:

![bbb-term terminalparsegennemløb pr. belastning](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Enhed i tabellen `MiB/s`, jo højere, jo bedre:

| Belastning         | Gennemløb |
| --------------- | -----: |
| Gentagen SGR       |    1039.1 |
| Ren ASCII          |     700.3 |
| Blandet ANSI/UTF-8 |     673.0 |
| Rullespam          |     507.5 |
| Ren CJK            |     315.8 |
| Blandet CJK        |     206.3 |

Delta-indkodning 19.7 µs, delta-dekodning 30.4 µs, ANSI-rendering 27.5 µs, tasteforudsigelse 44.2 ns.
