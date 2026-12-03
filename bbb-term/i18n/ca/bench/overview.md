Microbenchmark Criterion en un sol dispositiu (Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Cabal d'anàlisi VT en una pantalla de 200×60:

![bbb-term: cabal d'anàlisi del terminal sota diferents càrregues](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Unitats de la taula: `MiB/s`, més gran és millor:

| Càrrega                     |  Cabal |
| --------------- | -----: |
| SGR repetit                 | 1039.1 |
| ASCII pur                   |  700.3 |
| ANSI/UTF-8 barrejat         |  673.0 |
| Desplaçament de la pantalla |  507.5 |
| CJK pur                     |  315.8 |
| CJK barrejat                |  206.3 |

Codificació diferencial: 19.7 µs, descodificació diferencial: 30.4 µs, representació ANSI: 27.5 µs, predicció de tecla: 44.2 ns.
