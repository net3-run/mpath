Makina bakarreko Criterion mikrobenchmarka (Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 200×60 pantailako VT analisiaren errendimendua:

![bbb-term terminalaren analisiaren errendimendua karga-moten arabera](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Taulan unitatea `MiB/s` da; zenbat eta handiagoa, hobe:

| Karga              | Errendimendua |
| --------------- | -----: |
| SGR errepikatua    |        1039.1 |
| ASCII hutsa        |         700.3 |
| ANSI/UTF-8 nahasia |         673.0 |
| Korritze-jarioa    |         507.5 |
| CJK hutsa          |         315.8 |
| CJK nahasia        |         206.3 |

Diff kodeketa 19.7 µs, Diff deskodeketa 30.4 µs, ANSI errendatzea 27.5 µs, tekla-aurreikuspena 44.2 ns.
