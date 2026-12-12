Local loopback benchmarks (3 implementations × 2 scenarios): mpath delivers approximately 1.5× overall versus QUIC (1.68× stream throughput, 1.38× P50 RTT), while versus TCP it delivers 0.07× stream throughput and 1.45× P50 RTT.

![End-to-end stream throughput and RTT comparison of mpath-hio against competitors](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Competitor Comparison

### Stream Throughput

Units in the table: `MiB/s`. Higher values are better:

| Implementation | Stream throughput | Relative to mpath | Relative to QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Round-Trip Latency

Units in the table: `µs`. Lower values are better. Values relative to QUIC/TCP are formatted as `P50 ratio / P95 ratio`:

| Implementation | P50 | P95 | Relative to QUIC (P50/P95) | Relative to TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Internal Hot Paths

Single-machine Criterion microbenchmarks (Apple M2 Max, 12 cores, 64 GiB, macOS arm64, `rustc 1.102.0-nightly`). Zero-copy and page-pool hot paths:

![mpath-hio zero-copy and memory-pool hot-path latency](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Table units are `ns/op`; lower is better:

| Path                             |   Mean |
| ----------------------- | -----: |
| GRO shared zero-copy 44 segments |  187.2 |
| GRO copy 44 segments             | 1590.4 |
| Page-pool seal/open 1380 B       |  183.6 |
| Heap-copy seal/open 1380 B       |  179.3 |

UDP 64×1380 batch send/receive 352.0 µs (239.3 MiB/s), TCP loopback RTT 37.2 µs; timer tick per session 11.5 to 40.6 ns.

For the full breakdown, see “Performance Benchmark Details” at the end of this document.
