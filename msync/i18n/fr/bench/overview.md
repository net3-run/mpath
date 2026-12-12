Sur 7 ensembles de liaisons publiques réelles (agrégation UDP sur 4 ports, comparaison avec `rsync` ; les liaisons en dépassement de délai sont comptées selon leur borne inférieure pour une moyenne géométrique de même référence `≥`) :

![Comparaison des performances de transfert public multi-hôtes de msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Scénario de test                 | msync (s) |   rsync -a (s) | rsync -az (s) | Accélération vs -a | Accélération vs -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Fichier unique non compressible `.tar.xz` |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Fichier unique compressible `.tar`      |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 petits fichiers décompressés        |      2.51 | ≥10.68 (2 timeouts) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Incrément en fin +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incrément intermédiaire +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
