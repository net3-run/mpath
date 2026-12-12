Prek 7 resničnih javnih omrežnih povezav (agregacija 4 UDP-priključkov, primerjava z `rsync`; prekoračitve se po spodnji meji časa izteka prištejajo v geometrijsko povprečje po istem merilu `≥`):

![Primerjava zmogljivosti prenosa s msync med več stroji po javnih omrežjih](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testni scenarij                 | msync (s) |   rsync -a (s) | rsync -az (s) | Pospešek glede na -a | Pospešek glede na -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Ne stisljiva posamezna datoteka `.tar.xz` |      3.24 | ≥10.83 (1 časovni iztek) |             - |       ≥3.34x |             - |
| Stisljiva posamezna datoteka `.tar`      |      2.62 |  ≥8.67 (1 časovni iztek) | ≥6.09 (1 časovni iztek) |       ≥3.31x |        ≥2.33x |
| 2290 razpakiranih majhnih datotek        |      2.51 | ≥10.68 (2 časovna izteka) | ≥6.49 (1 časovni iztek) |       ≥4.26x |        ≥2.59x |
| Koncevni prirastek +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Sredinski prirastek +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
