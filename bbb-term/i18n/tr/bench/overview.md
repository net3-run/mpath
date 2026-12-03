Tek makine Criterion mikrobenchmark'ı (Apple M2 Max (12 çekirdek, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 200×60 ekran VT ayrıştırma verimi:

![bbb-term terminal ayrıştırmanın iş yüklerine göre verimi](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Tablodaki birim `MiB/s`; değer büyüdükçe daha iyidir:

| İş yükü            |  Verim |
| --------------- | -----: |
| Tekrarlanan SGR    | 1039,1 |
| Saf ASCII          |  700,3 |
| Karışık ANSI/UTF-8 |  673,0 |
| Ekran kaydırma     |  507,5 |
| Saf CJK            |  315,8 |
| Karışık CJK        |  206,3 |

Fark kodlama 19,7 µs, fark kod çözme 30,4 µs, ANSI işleme 27,5 µs, tuş tahmini 44,2 ns.
