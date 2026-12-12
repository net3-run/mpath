A través de 7 grupos de enlaces públicos reais (agregación UDP de 4 portas, comparado con `rsync`; os enlaces con tempo esgotado incorpóranse segundo o seu límite inferior na media xeométrica coa mesma métrica `≥`):

![Comparación do rendemento de transmisión pública multihost de msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Escenario de proba                 | msync (s) |   rsync -a (s) | rsync -az (s) | Aceleración respecto a -a | Aceleración respecto a -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Ficheiro único non compresible `.tar.xz` |      3.24 | ≥10.83 (1 con tempo esgotado) |             - |       ≥3.34x |             - |
| Ficheiro único compresible `.tar`      |      2.62 |  ≥8.67 (1 con tempo esgotado) | ≥6.09 (1 con tempo esgotado) |       ≥3.31x |        ≥2.33x |
| 2290 ficheiros pequenos descomprimidos        |      2.51 | ≥10.68 (2 con tempo esgotado) | ≥6.49 (1 con tempo esgotado) |       ≥4.26x |        ≥2.59x |
| Incremento final +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incremento intermedio +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
