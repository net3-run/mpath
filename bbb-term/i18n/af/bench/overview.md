Criterion-mikrobenchmark op 'n enkele masjien (Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). VT-ontledingsdeurset vir 'n 200×60-skerm:

![bbb-term se terminaalontledingsdeurset per werklading](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Eenhede in die tabel is `MiB/s`; hoe groter, hoe beter:

| Werklading          | Deurset |
| --------------- | -----: |
| Herhaalde SGR       |  1039.1 |
| Suiwer ASCII        |   700.3 |
| Gemengde ANSI/UTF-8 |   673.0 |
| Skermrol            |   507.5 |
| Suiwer CJK          |   315.8 |
| Gemengde CJK        |   206.3 |

Diff-enkodering 19.7 µs, diff-dekodering 30.4 µs, ANSI-weergawe 27.5 µs, toetsaanslagvoorspelling 44.2 ns.
