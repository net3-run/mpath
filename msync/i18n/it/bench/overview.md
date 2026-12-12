Su 7 gruppi di link pubblici reali (aggregazione UDP a 4 porte, a confronto con `rsync`; i link in timeout sono conteggiati al limite inferiore del timeout nella media geometrica omogenea `≥`):

![Confronto delle prestazioni di trasferimento multi-host su rete pubblica di msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Scenario di test                 | msync (s) |   rsync -a (s) | rsync -az (s) | Accel. rispetto a -a | Accel. rispetto a -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Singolo file non comprimibile `.tar.xz` |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Singolo file comprimibile `.tar`      |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 piccoli file decompressi        |      2.51 | ≥10.68 (2 timeout) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Incremento in coda +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incremento intermedio +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
