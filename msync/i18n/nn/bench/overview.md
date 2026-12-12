Over 7 grupper med sanne offentlege nettverksforbindingar (4-portars UDP-aggregering, samanlikna med `rsync`; tidsoverskridande forbindingar blir rekna inn ved nedre grense for tidsoverskridinga i same geometriske gjennomsnitt `≥`):

![Samanlikning av overføringseffektiviteten til msync over offentlege nettverk med fleire vertar](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testscenario                 | msync (s) |   rsync -a (s) | rsync -az (s) | Snøggare enn -a | Snøggare enn -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Éin ikkje-komprimerbar fil `.tar.xz` |      3.24 | ≥10.83 (1 tidsoverskriding) |             - |       ≥3.34x |             - |
| Éin komprimerbar fil `.tar`      |      2.62 |  ≥8.67 (1 tidsoverskriding) | ≥6.09 (1 tidsoverskriding) |       ≥3.31x |        ≥2.33x |
| 2290 små utpakka filar        |      2.51 | ≥10.68 (2 tidsoverskridingar) | ≥6.49 (1 tidsoverskriding) |       ≥4.26x |        ≥2.59x |
| Inkrementelt tillegg på slutten +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkrementelt tillegg midtvegs +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
