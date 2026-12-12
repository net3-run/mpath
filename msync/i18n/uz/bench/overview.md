7 ta haqiqiy umumiy internet kanali bo‘ylab (4 portli UDP agregatsiyasi, `rsync` bilan taqqoslash; o‘tish muddati oshgan kanallar o‘tish muddatining quyi chegarasi bo‘yicha bir xil mezondagi geometrik o‘rtachaga kiritiladi `≥`):

![msync’ning ko‘p hostli umumiy internet orqali uzatish unumdorligini taqqoslash](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Sinov ssenariysi                 | msync (s) |   rsync -a (s) | rsync -az (s) | -a ga nisbatan tezlashuv | -az ga nisbatan tezlashuv |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Siqilmaydigan bitta `.tar.xz` fayl |      3.24 | ≥10.83 (1 ta o‘tish muddati oshgan) |             - |       ≥3.34x |             - |
| Siqiladigan bitta `.tar` fayl      |      2.62 |  ≥8.67 (1 ta o‘tish muddati oshgan) | ≥6.09 (1 ta o‘tish muddati oshgan) |       ≥3.31x |        ≥2.33x |
| 2290 ta arxivdan chiqarilgan kichik fayl        |      2.51 | ≥10.68 (2 ta o‘tish muddati oshgan) | ≥6.49 (1 ta o‘tish muddati oshgan) |       ≥4.26x |        ≥2.59x |
| Fayl oxiriga +64 KiB qo‘shimcha         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Fayl o‘rtasiga +64 KiB qo‘shimcha         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
