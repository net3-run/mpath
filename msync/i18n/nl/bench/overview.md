Over 7 echte openbare netwerkkoppelingen (4-poorts UDP-aggregatie, vergeleken met `rsync`; bij time-out wordt de ondergrens meegerekend in een geometrisch gemiddelde met dezelfde meetmethode `≥`):

![Prestatievergelijking van msync voor overdracht over meerdere hosts via openbare netwerken](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testscenario                | msync (s) |   rsync -a (s) | rsync -az (s) | Versnelling t.o.v. -a | Versnelling t.o.v. -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Oncomprimeerbaar enkel bestand `.tar.xz` |      3.24 | ≥10.83 (1 time-out) |             - |       ≥3.34x |             - |
| Comprimeerbaar enkel bestand `.tar`      |      2.62 |  ≥8.67 (1 time-out) | ≥6.09 (1 time-out) |       ≥3.31x |        ≥2.33x |
| 2290 uitgepakte kleine bestanden        |      2.51 | ≥10.68 (2 time-outs) | ≥6.49 (1 time-out) |       ≥4.26x |        ≥2.59x |
| Incrementele toevoeging aan het einde +64 KiB |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Incrementele toevoeging in het midden +64 KiB |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
