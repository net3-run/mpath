Mikrobenchmark Criterion na jednom stroji (Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Priepustnosť parsovania VT na obrazovke 200×60:

![Priepustnosť parsovania jednotlivých záťaží v termináli bbb-term](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Jednotka v tabuľke je `MiB/s`, čím vyššia hodnota, tým lepšie:

| Záťaž                             | Priepustnosť |
| --------------- | -----: |
| Opakované SGR                     |       1039,1 |
| Čisté ASCII                       |        700,3 |
| Zmiešané ANSI/UTF-8               |        673,0 |
| Rolovanie a zahlcovanie obrazovky |        507,5 |
| Čisté CJK                         |        315,8 |
| Zmiešané CJK                      |        206,3 |

Rozdielové kódovanie 19,7 µs, rozdielové dekódovanie 30,4 µs, vykresľovanie ANSI 27,5 µs, predikcia klávesov 44,2 ns.
