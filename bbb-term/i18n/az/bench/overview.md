Tək maşında Criterion mikrobenchmarkı (Apple M2 Max (12 nüvə, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). 200×60 ekran üçün VT təhlilinin ötürmə qabiliyyəti:

![bbb-term terminal təhlilinin müxtəlif yüklər üzrə ötürmə qabiliyyəti](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Cədvəldə ölçü vahidi `MiB/s`-dir, göstərici nə qədər böyükdürsə, bir o qədər yaxşıdır:

| Yük                | Ötürmə qabiliyyəti |
| --------------- | -----: |
| Təkrarlanan SGR    |             1039.1 |
| Yalnız ASCII       |              700.3 |
| Qarışıq ANSI/UTF-8 |              673.0 |
| Sürüşdürmə axını   |              507.5 |
| Yalnız CJK         |              315.8 |
| Qarışıq CJK        |              206.3 |

Fərqin kodlaşdırılması 19.7 µs, fərqin dekodlaşdırılması 30.4 µs, ANSI renderinqi 27.5 µs, düymə basılmasının proqnozlaşdırılması 44.2 ns.
