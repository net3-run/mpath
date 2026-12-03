Criterion-mikrobenchmark yhdellä koneella (Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-jäsentämisen suoritusteho 200×60-näytöllä:

![bbb-term-päätteen jäsentämisen suoritusteho eri kuormilla](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Taulukon yksikkö on `MiB/s`; suurempi arvo on parempi:

| Kuorma           | Suoritusteho |
| --------------- | -----: |
| Toistuva SGR     |       1039.1 |
| Pelkkä ASCII     |        700.3 |
| ANSI/UTF-8-seos  |        673.0 |
| Jatkuva vieritys |        507.5 |
| Pelkkä CJK       |        315.8 |
| CJK-seos         |        206.3 |

Diff-koodaus 19.7 µs, diff-dekoodaus 30.4 µs, ANSI-renderöinti 27.5 µs, näppäinpainallusten ennustaminen 44.2 ns.
