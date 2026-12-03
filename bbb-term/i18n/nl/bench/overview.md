Enkelsysteem-Criterion-microbenchmarks (Apple M2 Max (12 kernen, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-parsingdoorvoer voor een 200×60 scherm:

![bbb-term terminalparsingdoorvoer bij verschillende belastingen](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Eenheid in de tabel: `MiB/s`, hoger is beter:

| Belasting              | Doorvoer |
| --------------- | -----: |
| Herhalende SGR         |   1039.1 |
| Puur ASCII             |    700.3 |
| Gemengd ANSI/UTF-8     |    673.0 |
| Scrollend schermvullen |    507.5 |
| Puur CJK               |    315.8 |
| CJK gemengd            |    206.3 |

Diff-coderen 19,7 µs, diff-decoderen 30,4 µs, ANSI-renderen 27,5 µs, toetsvoorspelling 44,2 ns.
