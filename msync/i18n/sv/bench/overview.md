Över 7 verkliga publika nätverkslänkar (4-portars UDP-aggregering, jämfört med `rsync`; tidsöverskridande länkar räknas in med den lägre gränsen för tidsöverskridande i samma geometriska medelvärde `≥`):

![msyncs prestandajämförelse för överföring över publika nätverk med flera värdar](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testscenario                 | msync (s) |   rsync -a (s) | rsync -az (s) | Acceleration jämfört med -a | Acceleration jämfört med -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Okomprimerbar enskild fil `.tar.xz` |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Komprimerbar enskild fil `.tar`      |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 utpackade småfiler        |      2.51 | ≥10.68 (2 timeout) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Slutinkrement +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Mitteninkrement +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
