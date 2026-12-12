Über 7 reale öffentliche Netzwerkketten (4-Port-UDP-Aggregation, im Vergleich zu `rsync`; bei Timeouts wird der untere Grenzwert in den geometrischen Mittelwert nach demselben Maßstab eingerechnet `≥`):

![Leistungsvergleich von msync bei der öffentlichen Übertragung über mehrere Hosts](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testfall                   | msync (s) |   rsync -a (s) | rsync -az (s) | Beschleunigung gegenüber -a | Beschleunigung gegenüber -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Unkomprimierbare Einzeldatei `.tar.xz` |      3.24 | ≥10.83 (1 Timeout) |             - |       ≥3.34x |             - |
| Komprimierbare Einzeldatei `.tar`      |      2.62 |  ≥8.67 (1 Timeout) | ≥6.09 (1 Timeout) |       ≥3.31x |        ≥2.33x |
| 2290 entpackte kleine Dateien        |      2.51 | ≥10.68 (2 Timeouts) | ≥6.49 (1 Timeout) |       ≥4.26x |        ≥2.59x |
| Inkrement am Ende +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkrement in der Mitte +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
