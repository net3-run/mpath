Criterion microbenchmark sa isang makina (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput ng data plane:

![Throughput ng hot path ng data plane ng mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Ang yunit sa talahanayan ay `GiB/s`, mas malaki ay mas mabuti:

| Workload                                         | Throughput |
| ------------------------ | ----: |
| Pag-encode/decode ng header ng data frame        |      19.93 |
| Out-of-order reassembly sa apat na path ng 1 MiB |       6.99 |
| SACK recovery sa 4 path na may 5% packet loss    |       0.75 |

Sa bawat operasyon: pag-encode/decode ng frame header 60.8 ns, pag-encode/decode ng ACK 104.0 ns; loopback ng 1k packet 1.07 ms (1.07 µs/packet).
