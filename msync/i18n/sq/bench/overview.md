Për 7 grupe lidhjesh reale publike (agregim UDP me 4 porta, krahasim me `rsync`; lidhjet me skadencë llogariten sipas kufirit të poshtëm të skadencës për mesataren gjeometrike të njëjtë `≥`):

![Krahasimi i performancës së transmetimit publik me shumë hosta i msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Skenari i testimit        | msync (s) |   rsync -a (s) | rsync -az (s) | Përshpejtim krahasuar me -a | Përshpejtim krahasuar me -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Skedar i vetëm i pashkurtueshëm `.tar.xz` |      3.24 | ≥10.83 (1 skadencë) |             - |       ≥3.34x |             - |
| Skedar i vetëm i shkurtueshëm `.tar`      |      2.62 |  ≥8.67 (1 skadencë) | ≥6.09 (1 skadencë) |       ≥3.31x |        ≥2.33x |
| 2290 skedarë të vegjël të shpalosur        |      2.51 | ≥10.68 (2 skadencë) | ≥6.49 (1 skadencë) |       ≥4.26x |        ≥2.59x |
| Shtesë në fund +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Shtesë në mes +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
