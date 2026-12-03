Single-machine na Criterion microbenchmark (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput ng VT parsing para sa 200×60 na screen:

![bbb-term throughput ng terminal parsing sa bawat workload](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Ang unit sa talahanayan ay `MiB/s`; mas mataas, mas mabuti:

| Workload                        | Throughput |
| --------------- | -----: |
| Paulit-ulit na SGR              |     1039.1 |
| Puro ASCII                      |      700.3 |
| Pinaghalong ANSI/UTF-8          |      673.0 |
| Pag-scroll at pagbaha sa screen |      507.5 |
| Puro CJK                        |      315.8 |
| Pinaghalong CJK                 |      206.3 |

Pag-encode ng delta 19.7 µs, pag-decode ng delta 30.4 µs, pag-render ng ANSI 27.5 µs, prediksyon ng keystroke 44.2 ns.
