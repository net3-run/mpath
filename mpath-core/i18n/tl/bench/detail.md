Oras ng pagsusuri: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latency ng data plane

Unit sa talahanayan ay `ns`, mas mababa ang mas maganda; 1k packet loopback ay per-packet average.

| Benchmark                            |        Mean |
| ------------------------ | ----------: |
| Encode/decode ng data frame header   |        60.8 |
| Encode/decode ng ACK frame           |       104.0 |
| 1k packet loopback I/O (per-packet)  |     1,067.6 |
| 1 MiB 4-path out-of-order reassembly |   139,725.3 |
| 4-path 5% packet loss SACK recovery  | 1,610,945.6 |

### Throughput ng data plane

Unit sa talahanayan ay `GiB/s`, mas mataas ang mas maganda.

| Benchmark                            | Throughput |
| ------------------------ | ----: |
| Encode/decode ng data frame header   |      19.93 |
| 1 MiB 4-path out-of-order reassembly |       6.99 |
| 4-path 5% packet loss SACK recovery  |       0.75 |

Ang 1k packet loopback ay 0.94 Mpps.

### Paraan ng pagsusuri

Bawat benchmark ay may 3 segundo ng warm-up nang hiwalay, pagkatapos kinukuha ang 100 samples para sa mean. Ang frame header at ACK encode/decode ay gumagamit ng 1300-byte payload; ang 4-path recovery ay fixed 5% packet loss at 1.3 MB total; ang out-of-order reassembly ay gumagamit ng 1 MiB message, bawat block ay out-of-order na dumating.

### Reproduce

```sh
cargo bench -p mpath-core --bench core_hotpath
```
