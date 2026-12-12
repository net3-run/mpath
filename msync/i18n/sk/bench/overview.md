cez 7 skupín skutočných verejných internetových prepojení (4-portová UDP agregácia, porovnanie s `rsync`; prepojenia s prekročením časového limitu sa započítavajú podľa dolnej hranice do geometrického priemeru rovnakého rozsahu `≥`):

![Porovnanie výkonu prenosu cez verejný internet medzi viacerými hostiteľmi pomocou msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testovací scenár                 | msync (s) |   rsync -a (s) | rsync -az (s) | zrýchlenie oproti -a | zrýchlenie oproti -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Nekomprimovaný jediný súbor `.tar.xz` |      3.24 | ≥10.83 (1 prekročenie) |             - |       ≥3.34x |             - |
| Komprimovaný jediný súbor `.tar`      |      2.62 |  ≥8.67 (1 prekročenie) | ≥6.09 (1 prekročenie) |       ≥3.31x |        ≥2.33x |
| 2290 malých rozbalených súborov        |      2.51 | ≥10.68 (2 prekročenia) | ≥6.49 (1 prekročenie) |       ≥4.26x |        ≥2.59x |
| Inkrementálny prírastok na konci +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkrementálny prírastok uprostred +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
