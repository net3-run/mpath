Single-machine Criterion microbenchmarks (Apple M2 Max, 12 cores, 64 GiB, macOS arm64, `rustc 1.102.0-nightly`). Zero-copy and page-pool hot paths:

![mpath-hio zero-copy and memory-pool hot-path latency](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Table units are `ns/op`; lower is better:

| Path                             |   Mean |
| -------------------------------- | -----: |
| GRO shared zero-copy 44 segments |  187.2 |
| GRO copy 44 segments             | 1590.4 |
| Page-pool seal/open 1380 B       |  183.6 |
| Heap-copy seal/open 1380 B       |  179.3 |

UDP 64×1380 batch send/receive 352.0 µs (239.3 MiB/s), TCP loopback RTT 37.2 µs; timer tick per session 11.5 to 40.6 ns.
