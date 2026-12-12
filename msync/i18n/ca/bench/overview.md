En 7 grups d'enllaços reals de xarxa pública (agregació UDP de 4 ports, comparació amb `rsync`; els enllaços amb temps d'espera superat es comptabilitzen amb el límit inferior del temps d'espera per a la mitjana geomètrica amb el mateix criteri `≥`):

![Comparativa del rendiment de transferència pública en multihost de msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Escenari de prova                 | msync (s) |   rsync -a (s) | rsync -az (s) | Acceleració respecte a -a | Acceleració respecte a -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Fitxer únic incompressible `.tar.xz` |      3.24 | ≥10.83 (1 timeout) |             - |       ≥3.34x |             - |
| Fitxer únic compressible `.tar`      |      2.62 |  ≥8.67 (1 timeout) | ≥6.09 (1 timeout) |       ≥3.31x |        ≥2.33x |
| 2290 fitxers petits descomprimits        |      2.51 | ≥10.68 (2 timeouts) | ≥6.49 (1 timeout) |       ≥4.26x |        ≥2.59x |
| Increment final +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Increment intermedi +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
