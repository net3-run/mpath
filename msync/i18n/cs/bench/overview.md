Po 7 skupinách skutečných veřejných síťových spojů (agregace 4 UDP portů, srovnání s `rsync`; spojení s přesčasem se započítávají do geometrického průměru na dolní hranici časového limitu, stejná metodika `≥`):

![Srovnání výkonu multihost přenosu msync přes veřejnou síť](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testovací scénář              | msync (s) | rsync -a (s) | rsync -az (s) | Zrychlení oproti -a | Zrychlení oproti -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Nekompresovatelný jednotlivý soubor `.tar.xz` |      3.24 | ≥10.83 (1× přesčas) |             - |       ≥3.34x |             - |
| Kompresovatelný jednotlivý soubor `.tar`      |      2.62 |  ≥8.67 (1× přesčas) | ≥6.09 (1× přesčas) |       ≥3.31x |        ≥2.33x |
| 2290 rozbalených malých souborů        |      2.51 | ≥10.68 (2× přesčas) | ≥6.49 (1× přesčas) |       ≥4.26x |        ≥2.59x |
| Přírůstek na konci +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Přírůstek uprostřed +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
