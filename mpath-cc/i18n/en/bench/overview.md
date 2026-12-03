Single-machine Criterion micro-benchmark (Apple M2 Max (12-core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Each sample completes one ACK enqueue, one send decision, and one send timestamp:

![Per-decision latency for each congestion mode in mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Units in the table are `ns/op`; lower is better:

| Mode      | Mean |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
