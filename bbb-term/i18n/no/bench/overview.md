Criterion-mikrobenchmark på én maskin (Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-parsegjennomstrømning for en 200×60-skjerm:

![bbb-term gjennomstrømning for terminalparsing ved ulike arbeidsbelastninger](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Enheten i tabellen er `MiB/s`; høyere er bedre:

| Arbeidsbelastning   | Gjennomstrømning |
| --------------- | -----: |
| Gjentatt SGR        |           1039.1 |
| Ren ASCII           |            700.3 |
| Blandet ANSI/UTF-8  |            673.0 |
| Rullende skjermspam |            507.5 |
| Ren CJK             |            315.8 |
| Blandet CJK         |            206.3 |

Differansekoding 19.7 µs, differansedekoding 30.4 µs, ANSI-rendering 27.5 µs, tastetrykkprediksjon 44.2 ns.
