Lokal na loopback test (3 implementasyon × 2 uri ng sitwasyon): sa kabuuan, humigit-kumulang 1.5 beses ang mpath kumpara sa QUIC (1.68 beses sa stream throughput, 1.38 beses sa P50 RTT), habang 0.07 beses lamang sa stream throughput at 1.45 beses sa P50 RTT kumpara sa TCP.

![mpath-hio end-to-end stream throughput at RTT: paghahambing sa mga kakumpitensya](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Paghahambing sa mga kakumpitensya

### Stream throughput

Ang yunit sa talahanayan ay `MiB/s`; mas mataas ang halaga, mas maganda:

| Implementasyon  | Stream throughput | Kumpara sa mpath | Kumpara sa QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Round-trip latency

Ang yunit sa talahanayan ay `µs`; mas mababa ang halaga, mas maganda. Ang format para sa kumpara sa QUIC/TCP ay `P50 ratio / P95 ratio`:

| Implementasyon  | P50 | P95 | Kumpara sa QUIC (P50/P95) | Kumpara sa TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Internal na hot path

Single-machine Criterion microbenchmark (Apple M2 Max (12-core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Zero-copy at page-pool hot path:

![Oras na ginugol ng mpath-hio sa zero-copy at memory-pool hot path](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Ang yunit sa talahanayan ay `ns/op`; mas mababa ang halaga, mas maganda:

| Path                    |   Mean |
| ----------------------- | -----: |
| GRO shared zero-copy 44 segments    |  187.2 |
| GRO copy 44 segments          | 1590.4 |
| Page-pool seal/open 1380 B   |  183.6 |
| Heap copy seal/open 1380 B |  179.3 |

UDP 64×1380 batch send/receive: 352.0 µs (239.3 MiB/s); TCP loopback RTT: 37.2 µs; bawat session sa scheduled wheel: 11.5 hanggang 40.6 ns.

Tingnan ang "Detalye ng performance evaluation" sa dulo ng dokumento para sa kumpletong paghahati-hati.
