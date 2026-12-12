Sa 7 set ng totoong pampublikong network link (4-port UDP aggregation, ikumpara sa `rsync`; ang mga link na may timeout ay isama sa geometric mean na may parehong criteria gamit ang lower bound ng timeout `≥`):

![Paghahambing ng performance ng msync sa multi-host public network transfer](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Sitwasyon ng pagsubok        | msync (s) |   rsync -a (s) | rsync -az (s) | Pabilis kumpara sa -a | Pabilis kumpara sa -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Hindi ma-compress na single file `.tar.xz` |      3.24 | ≥10.83 (1 nag-timeout) |             - |       ≥3.34x |             - |
| Ma-compress na single file `.tar`      |      2.62 |  ≥8.67 (1 nag-timeout) | ≥6.09 (1 nag-timeout) |       ≥3.31x |        ≥2.33x |
| 2290 na maliliit na file pagkatapos i-extract        |      2.51 | ≥10.68 (2 nag-timeout) | ≥6.49 (1 nag-timeout) |       ≥4.26x |        ≥2.59x |
| Incremental sa dulo +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incremental sa gitna +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
