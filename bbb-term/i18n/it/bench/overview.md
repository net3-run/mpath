Microbenchmark Criterion su singola macchina (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput di parsing VT su schermo 200×60:

![bbb-term Throughput di parsing del terminale per ciascun carico](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Unità nella tabella: `MiB/s`, più alto è meglio:

| Carico           | Throughput |
| --------------- | -----: |
| SGR ripetuto     |     1039.1 |
| ASCII puro       |      700.3 |
| ANSI/UTF-8 misto |      673.0 |
| Scorrimento      |      507.5 |
| CJK puro         |      315.8 |
| CJK misto        |      206.3 |

Codifica differenziale 19,7 µs, decodifica differenziale 30,4 µs, rendering ANSI 27,5 µs, previsione tasto 44,2 ns.
