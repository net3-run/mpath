Através de 7 grupos de links públicos reais (agregação UDP de 4 portas, em comparação com `rsync`; links com timeout são contabilizados pelo limite inferior do timeout na média geométrica de mesmo critério `≥`):

![Comparação de desempenho de transmissão pública multi-hóste do msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Cenário de teste                 | msync (s) |   rsync -a (s) | rsync -az (s) | Aceleração em relação a -a | Aceleração em relação a -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Arquivo único não compactável `.tar.xz` |      3.24 | ≥10.83 (1 com timeout) |             - |       ≥3.34x |             - |
| Arquivo único compactável `.tar`      |      2.62 |  ≥8.67 (1 com timeout) | ≥6.09 (1 com timeout) |       ≥3.31x |        ≥2.33x |
| 2290 pequenos arquivos descompactados        |      2.51 | ≥10.68 (2 com timeout) | ≥6.49 (1 com timeout) |       ≥4.26x |        ≥2.59x |
| Incremento final +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incremento intermediário +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
