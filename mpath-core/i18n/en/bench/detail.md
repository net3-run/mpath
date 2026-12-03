Evaluation time: 2026-12-01; Apple M2 Max (12-core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Data Plane Latency

Units in the table: `ns`, lower is better; 1k-packet loopback is amortized per packet.

| Benchmark                             |        Mean |
| ------------------------ | ----------: |
| Data frame header codec               |        60.8 |
| ACK frame codec                       |       104.0 |
| 1k-packet loopback RX/TX (per packet) |     1,067.6 |
| 1 MiB 4-path out-of-order reassembly  |   139,725.3 |
| 4-path 5% loss SACK recovery          | 1,610,945.6 |

### Data Plane Throughput

Units in the table: `GiB/s`, higher is better.

| Benchmark                            | Throughput |
| ------------------------ | ----: |
| Data frame header codec              |      19.93 |
| 1 MiB 4-path out-of-order reassembly |       6.99 |
| 4-path 5% loss SACK recovery         |       0.75 |

1k-packet loopback: 0.94 Mpps.

### Benchmark Methodology

Each benchmark is independently warmed up for 3 s, then 100 samples are collected and averaged. Frame header and ACK codec use a 1300-byte payload; 4-path recovery uses a fixed 5% loss rate and 1.3 MB total; out-of-order reassembly uses a 1 MiB message with each chunk arriving out of order.

### Reproduction

```sh
cargo bench -p mpath-core --bench core_hotpath
```
