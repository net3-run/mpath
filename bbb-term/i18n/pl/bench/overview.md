Samodzielny mikrobenchmark Criterion (Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Przepustowość analizy VT dla ekranu 200×60:

![Przepustowość analizy terminala bbb-term dla poszczególnych obciążeń](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Jednostka w tabeli `MiB/s`, im większa, tym lepiej:

| Obciążenie                | Przepustowość |
| --------------- | -----: |
| Powtarzane SGR            |        1039.1 |
| Czysty ASCII              |         700.3 |
| Mieszany ANSI/UTF-8       |         673.0 |
| Przewijanie i odświeżanie |         507.5 |
| Czysty CJK                |         315.8 |
| Mieszany CJK              |         206.3 |

Kodowanie różnicowe 19,7 µs, dekodowanie różnicowe 30,4 µs, renderowanie ANSI 27,5 µs, przewidywanie naciśnięć klawiszy 44,2 ns.
