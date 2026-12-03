Evaluation date: 2026-12-01; Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Zero Copy and Page Pool

In the table, latency is in `ns` and throughput is in `GiB/s`.

| Path                              | Latency | Throughput |
| --------------------------------- | ------: | ---------: |
| GRO shared zero-copy, 44 segments |   187.2 |      302.0 |
| GRO copy, 44 segments             |  1590.4 |       35.6 |
| Page pool seal/open, 1380 B       |   183.6 |        7.0 |
| Heap copy seal/open, 1380 B       |   179.3 |        7.2 |

GRO throughput is calculated from the number of bytes sliced or copied and excludes subsequent protocol processing; both the page pool and heap paths include one full seal/open.

### Timing Wheel

Total time in the table is in `ns`; per-session time is the total divided by the number of sessions.

| Sessions | Total time | Per session |
| -------- | ---------: | ----------: |
| 1        |       40.6 |        40.6 |
| 64       |      831.8 |        13.0 |
| 1024     |   12,930.3 |        12.6 |
| 10000    |  115,319.5 |        11.5 |

### UDP and TCP

In the table, latency is in `µs` and throughput is in `MiB/s`.

| Benchmark                        | Latency | Throughput |
| -------------------------------- | ------: | ---------: |
| UDP 64×1380 batched send/receive |   352.0 |      239.3 |
| TCP loopback round trip, 1380 B  |    37.2 |       70.8 |

### Evaluation Methodology

The GRO shared path only slices the 44-segment superpacket, while the copy path copies the same bytes; both the page pool and heap paths perform one 1380-byte seal/open. Each round of the UDP benchmark sends 64 datagrams of 1380 bytes each and receives all of them back; the TCP benchmark completes one round trip over a loopback connection; the timing wheel performs one upsert and one expiration scan at each of 1, 64, 1024, and 10000 sessions.

### Reproduction

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
