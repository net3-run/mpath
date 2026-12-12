Yfir 7 raunverulegar almennt-netleiðir (4-porta UDP-söfnun, samanburður við `rsync`; leiðir með tímaþroti eru innifaldar í rótarmeðaltöluna `≥` samkvæmt neðri mörkum tímaþrots, sama mælikvarði):

![Samanburður afkösta yfirfærslu msync milli fleiri véla yfir almennt net](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Prófunarscenarió       | msync (s) |   rsync -a (s) | rsync -az (s) | Flýti miðað við -a | Flýti miðað við -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Óþjappanleg ein skrá `.tar.xz` |      3.24 | ≥10.83 (1 tímaþrot) |             - |       ≥3.34x |             - |
| Þjappanleg ein skrá `.tar`      |      2.62 |  ≥8.67 (1 tímaþrot) | ≥6.09 (1 tímaþrot) |       ≥3.31x |        ≥2.33x |
| 2290 smáskrár (útpakkaðar)      |      2.51 | ≥10.68 (2 tímaþrot) | ≥6.49 (1 tímaþrot) |       ≥4.26x |        ≥2.59x |
| Aukning við enda +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Aukning í miðju +64 KiB          |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
