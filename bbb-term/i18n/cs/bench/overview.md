Mikrobenchmark Criterion na jednom počítači (Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Propustnost parseru VT pro obrazovku 200×60:

![Propustnost parseru terminálu bbb-term při jednotlivých zátěžích](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Hodnoty v tabulce jsou uvedeny v `MiB/s`, čím vyšší, tím lépe:

| Zátěž              | Propustnost |
| --------------- | -----: |
| Opakované SGR      |      1039.1 |
| Pouze ASCII        |       700.3 |
| Smíšené ANSI/UTF-8 |       673.0 |
| Rolování obrazovky |       507.5 |
| Pouze CJK          |       315.8 |
| Smíšené CJK        |       206.3 |

Kódování rozdílů 19.7 µs, dekódování rozdílů 30.4 µs, vykreslování ANSI 27.5 µs, predikce stisků kláves 44.2 ns.
