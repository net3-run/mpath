Üle 7 reaalse avaliku internetiühenduse rühma (4-pordiline UDP agregeerimine, võrdlus `rsync`-iga; ajalõppu jõudnud ühendused arvestatakse ajalõpu alumise piiri järgi sama metoodika geomeetrilise keskmise arvutamisel `≥`):

![msync mitme hosti avaliku võrgu ülekande jõudluse võrdlus](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testistsenaarium                 | msync (s) |   rsync -a (s) | rsync -az (s) | Kiirendus -a suhtes | Kiirendus -az suhtes |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Tihendamatu üksikfail `.tar.xz` |      3.24 | ≥10.83 (1 aegumine) |             - |       ≥3.34x |             - |
| Tihendatav üksikfail `.tar`      |      2.62 |  ≥8.67 (1 aegumine) | ≥6.09 (1 aegumine) |       ≥3.31x |        ≥2.33x |
| 2290 dekompresseeritud väikest faili        |      2.51 | ≥10.68 (2 aegumist) | ≥6.49 (1 aegumine) |       ≥4.26x |        ≥2.59x |
| Lõpuosa juurdekasv +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Keskosa juurdekasv +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
