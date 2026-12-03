Standalone Criterion micro-benchmark (Apple M2 Max, 12 cores, 64 GiB, macOS arm64, `rustc 1.102.0-nightly`). VT parsing throughput on a 200×60 screen:

![bbb-term terminal parsing throughput per workload](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Units in the table are `MiB/s`; higher is better:

| Workload         | Throughput |
| --------------- | -----: |
| Repeated SGR     |     1039.1 |
| Pure ASCII       |      700.3 |
| Mixed ANSI/UTF-8 |      673.0 |
| Scroll flood     |      507.5 |
| Pure CJK         |      315.8 |
| Mixed CJK        |      206.3 |

Diff encoding 19.7 µs, diff decoding 30.4 µs, ANSI rendering 27.5 µs, key prediction 44.2 ns.
