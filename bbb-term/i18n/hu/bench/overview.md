Egygépes Criterion-mikrobenchmark (Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). A VT-elemzés átbocsátóképessége 200×60-as képernyőn:

![A bbb-term terminálelemzésének átbocsátóképessége különböző terheléseknél](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

A táblázat mértékegysége `MiB/s`; minél nagyobb az érték, annál jobb:

| Terhelés          | Átbocsátóképesség |
| --------------- | -----: |
| Ismétlődő SGR     |            1039.1 |
| Tiszta ASCII      |             700.3 |
| Vegyes ANSI/UTF-8 |             673.0 |
| Képernyőgörgetés  |             507.5 |
| Tiszta CJK        |             315.8 |
| Vegyes CJK        |             206.3 |

Diffkódolás 19.7 µs, diffdekódolás 30.4 µs, ANSI-renderelés 27.5 µs, billentyűleütés-előrejelzés 44.2 ns.
