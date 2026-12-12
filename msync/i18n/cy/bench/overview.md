Ar draws 7 set o gysylltiadau rhwydwaith cyhoeddus go iawn (cyfuno UDP 4 porth, o'i gymharu â `rsync`; mae cysylltiadau sydd wedi mynd dros amser yn cael eu cyfrif ar eu terfyn isaf amser yn y cyfartaledd geometrig o'r un safon `≥`):

![Cymhariaeth perfformiad trosglwyddo msync dros rwydwaith cyhoeddus aml-westeiwr](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Senario prawf                 | msync (s) |   rsync -a (s) | rsync -az (s) | Cyflymiad cymharol â -a | Cyflymiad cymharol â -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Ffeil unigol anghywasgadwy `.tar.xz` |      3.24 | ≥10.83 (1 wedi mynd dros amser) |             - |       ≥3.34x |             - |
| Ffeil unigol gywasgadwy `.tar`      |      2.62 |  ≥8.67 (1 wedi mynd dros amser) | ≥6.09 (1 wedi mynd dros amser) |       ≥3.31x |        ≥2.33x |
| 2290 o ffeiliau bach wedi'u dadgrynhoi        |      2.51 | ≥10.68 (2 wedi mynd dros amser) | ≥6.49 (1 wedi mynd dros amser) |       ≥4.26x |        ≥2.59x |
| Cynnydd ar y diwedd +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Cynnydd yn y canol +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
