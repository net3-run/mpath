Over 7 sæt virkelige offentlige netværksforbindelser (UDP-aggregering med 4 porte, sammenlignet med `rsync`; forbindelser med timeout medregnes med timeout-nedre grænse i det samme geometriske gennemsnit `≥`):

![msync-ydeevne ved overførsel over offentlige netværk mellem flere værter](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testscenarie                 | msync (s) |   rsync -a (s) | rsync -az (s) | Acceleration i forhold til -a | Acceleration i forhold til -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Ukomprimerbar enkeltfil `.tar.xz` |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Komprimerbar enkeltfil `.tar`      |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 udpakkede småfiler        |      2.51 | ≥10.68 (2 timeouts) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Inkrementel tilføjelse i slutningen +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkrementel tilføjelse midtvejs +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
