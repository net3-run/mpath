Criterion-mikrobenchmark på en enskild maskin (Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Genomströmning för VT-parsning på en 200×60-skärm:

![bbb-term: genomströmning för terminalparsning vid olika belastningar](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Enheten i tabellen är `MiB/s`; ju högre, desto bättre:

| Belastning         | Genomströmning |
| --------------- | -----: |
| Upprepad SGR       |         1039,1 |
| Ren ASCII          |          700,3 |
| Blandad ANSI/UTF-8 |          673,0 |
| Skrollspam         |          507,5 |
| Ren CJK            |          315,8 |
| Blandad CJK        |          206,3 |

Diff-kodning 19,7 µs, diff-avkodning 30,4 µs, ANSI-rendering 27,5 µs, tangentprediktion 44,2 ns.
