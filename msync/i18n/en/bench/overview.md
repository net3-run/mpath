Across 7 real public-network links (4-port UDP aggregation, benchmarked against `rsync`; timed-out links counted at the timeout lower bound into the like-for-like geometric mean `≥`):

![msync multi-host public-network transfer performance comparison](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Test scenario                        | msync (s) |        rsync -a (s) |     rsync -az (s) | Speedup vs -a | Speedup vs -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Incompressible single file `.tar.xz` |      3.24 |  ≥10.83 (1 timeout) |                 - |        ≥3.34x |              - |
| Compressible single file `.tar`      |      2.62 |   ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |        ≥3.31x |         ≥2.33x |
| 2,290 extracted small files          |      2.51 | ≥10.68 (2 timeouts) | ≥6.49 (1 timeout) |        ≥4.26x |         ≥2.59x |
| Tail incremental +64 KiB             |      1.74 |                4.52 |              4.16 |         2.60x |          2.39x |
| Mid-file incremental +64 KiB         |      1.42 |                4.08 |              3.74 |         2.88x |          2.64x |
