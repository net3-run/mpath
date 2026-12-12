7 farklı gerçek genel ağ bağlantısı üzerinden (4 portlu UDP birleştirme, `rsync` ile karşılaştırma; zaman aşımına uğrayan bağlantılar, zaman aşımı alt sınırı üzerinden aynı ölçekte geometrik ortalamaya dahil edilir `≥`):

![msync çoklu ana makine genel ağ aktarım performansı karşılaştırması](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Test senaryosu                    | msync (s) |   rsync -a (s) | rsync -az (s) | -a'ya göre hızlanma | -az'a göre hızlanma |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Sıkıştırılamayan tek dosya `.tar.xz` |      3.24 | ≥10.83 (1 zaman aşımı) |             - |       ≥3.34x |             - |
| Sıkıştırılabilir tek dosya `.tar`      |      2.62 |  ≥8.67 (1 zaman aşımı) | ≥6.09 (1 zaman aşımı) |       ≥3.31x |        ≥2.33x |
| 2290 adet küçük çıkarılmış dosya        |      2.51 | ≥10.68 (2 zaman aşımı) | ≥6.49 (1 zaman aşımı) |       ≥4.26x |        ≥2.59x |
| Sonda delta +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Ortada delta +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
