Mikrobenchmark Criterion na jednom računalu (Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Propusnost VT parsiranja za zaslon 200×60:

![Propusnost parsiranja terminala bbb-term za pojedina opterećenja](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Jedinica u tablici je `MiB/s`, a veća vrijednost je bolja:

| Opterećenje         | Propusnost |
| --------------- | -----: |
| Ponovljeni SGR      |     1039.1 |
| Samo ASCII          |      700.3 |
| Miješani ANSI/UTF-8 |      673.0 |
| Pomicanje zaslona   |      507.5 |
| Samo CJK            |      315.8 |
| Miješani CJK        |      206.3 |

Kodiranje razlika 19.7 µs, dekodiranje razlika 30.4 µs, ANSI iscrtavanje 27.5 µs, predviđanje pritisaka tipki 44.2 ns.
