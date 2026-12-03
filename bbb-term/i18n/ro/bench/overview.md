Microbenchmark Criterion pe o singură mașină (Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Debitul de analiză VT pentru un ecran de 200×60:

![Debitul de analiză al terminalului bbb-term pentru diferite sarcini](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Valorile din tabel sunt exprimate în `MiB/s`; cu cât sunt mai mari, cu atât mai bine:

| Sarcină                                |  Debit |
| --------------- | -----: |
| SGR repetat                            | 1039.1 |
| Numai ASCII                            |  700.3 |
| ANSI/UTF-8 mixt                        |  673.0 |
| Derulare cu reîmprospătare a ecranului |  507.5 |
| Numai CJK                              |  315.8 |
| CJK mixt                               |  206.3 |

Codificare diferențială 19.7 µs, decodificare diferențială 30.4 µs, randare ANSI 27.5 µs, predicție a apăsărilor de taste 44.2 ns.
