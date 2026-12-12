Pruebas en 7 enlaces públicos reales (agregación UDP de 4 puertos, en comparación con `rsync`; los enlaces con tiempo de espera agotado se incluyen en la media geométrica bajo el mismo criterio según el límite inferior de tiempo de espera `≥`):

![Comparación de rendimiento de transferencia pública multihost de msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Escenario de prueba                 | msync (s) |   rsync -a (s) | rsync -az (s) | Aceleración relativa a -a | Aceleración relativa a -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Archivo único no comprimible `.tar.xz` |      3.24 | ≥10.83 (1 agotado) |             - |       ≥3.34x |             - |
| Archivo único comprimible `.tar`      |      2.62 |  ≥8.67 (1 agotado) | ≥6.09 (1 agotado) |       ≥3.31x |        ≥2.33x |
| 2290 archivos pequeños descomprimidos        |      2.51 | ≥10.68 (2 agotados) | ≥6.49 (1 agotado) |       ≥4.26x |        ≥2.59x |
| Incremento en la cola +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incremento en el medio +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
