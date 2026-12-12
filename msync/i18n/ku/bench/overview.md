Di 7 koman lînkên tora giştî ya rastîn de (berhevkirina UDP ya 4 portan, li gel `rsync` re berawirdkirin; lînkên demderbasbûyî li gorî sînorê jêrîn ê demderbasbûnê di nav navgîniya geometrîk a heman pîvanê `≥` de têne hesibandin):

![Berawirdkirina performansa veguhastina tora giştî ya msync li ser gelek hostan](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Senaryoya ceribandinê         | msync (s) |   rsync -a (s) | rsync -az (s) | Lezandina li gorî -a | Lezandina li gorî -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Fayla yekane ya nekomprimkirî `.tar.xz` |      3.24 | ≥10.83 (1 demderbasbûn) |             - |       ≥3.34x |             - |
| Fayla yekane ya komprimkirî `.tar`      |      2.62 |  ≥8.67 (1 demderbasbûn) | ≥6.09 (1 demderbasbûn) |       ≥3.31x |        ≥2.33x |
| 2290 dosyeyên biçûk ên derkomprimkirî        |      2.51 | ≥10.68 (2 demderbasbûn) | ≥6.49 (1 demderbasbûn) |       ≥4.26x |        ≥2.59x |
| Zêdekirina dawiyê +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Zêdekirina navîn +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
