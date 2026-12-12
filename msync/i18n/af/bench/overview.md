Oor 7 werklike openbare netwerklyne (4-poort-UDP-aggregasie, vergeleke met `rsync`; oortydlyne word by hul oortyd-ongrens in die geometriese gemiddelde van dieselfde maat ingesluit `≥`):

![msync se vergelyking van openbare-netwerk-oordragprestasie oor verskeie gashere](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Toetssenario                 | msync (s) |   rsync -a (s) | rsync -az (s) | Versnelling relatief tot -a | Versnelling relatief tot -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Onsaamperbare enkel lêer `.tar.xz` |      3.24 | ≥10.83 (1 oortyd) |             - |       ≥3.34x |             - |
| Saamperbare enkel lêer `.tar`      |      2.62 |  ≥8.67 (1 oortyd) | ≥6.09 (1 oortyd) |       ≥3.31x |        ≥2.33x |
| 2290 ontpakte klein lêers        |      2.51 | ≥10.68 (2 oortyd) | ≥6.49 (1 oortyd) |       ≥4.26x |        ≥2.59x |
| Eind-increment +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Middel-increment +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
