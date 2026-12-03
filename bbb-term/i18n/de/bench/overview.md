Criterion-Mikrobenchmark auf einem Einzelrechner (Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-Parsing-Durchsatz für einen 200×60-Bildschirm:

![bbb-term Terminal-Parsing-Durchsatz für verschiedene Lasten](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Einheit in der Tabelle: `MiB/s`; je höher, desto besser:

| Last                | Durchsatz |
| --------------- | -----: |
| SGR-Wiederholung    |    1039.1 |
| Reines ASCII        |     700.3 |
| ANSI/UTF-8 gemischt |     673.0 |
| Scroll-Flut         |     507.5 |
| Reines CJK          |     315.8 |
| CJK gemischt        |     206.3 |

Diff-Kodierung 19.7 µs, Diff-Dekodierung 30.4 µs, ANSI-Rendering 27.5 µs, Tastenanschlagvorhersage 44.2 ns.
