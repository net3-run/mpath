Benchmark date: 2026-12-01; Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Per-Mode Latency

Units in the table are `ns/op`; lower is better.

| Mode      | Mean |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |

### Methodology

Each mode is first warmed up to steady state with 200 packets, 40 ms RTT, and a 1200-byte payload, then measures one ACK, one `decision`, and one `on_sent_at`. All three modes share the same input set to avoid bias from path state or sample ordering.

### Reproduction

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
