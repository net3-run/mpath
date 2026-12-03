Standalone Criterion microbenchmark (Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Data-plane throughput:

![mpath-core data-plane hot-path throughput](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Units in the table are `GiB/s`; higher is better:

| Workload                            | Throughput |
| ------------------------ | ----: |
| Data frame header codec             |      19.93 |
| 1 MiB 4-way out-of-order reassembly |       6.99 |
| 4-path 5% loss SACK recovery        |       0.75 |

Per operation: frame header codec 60.8 ns, ACK codec 104.0 ns; 1k-packet loopback 1.07 ms (1.07 µs/packet).
