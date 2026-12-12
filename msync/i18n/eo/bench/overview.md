Tra 7 enoj de realaj publikretaj ligiloj (4-porda UDP-agregado, kompare kun `rsync`; trotempaj ligiloj estas kalkulitaj laŭ la malsupra limo de trotempo en la komparebla geometria averaĝo `≥`):

![msync: komparo de la transsenda rendimento de pluraj maŝinoj tra publika reto](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testa scenaro                 | msync (s) |   rsync -a (s) | rsync -az (s) | Akcelo rilate al -a | Akcelo rilate al -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Nekomprimebla unuopa dosiero `.tar.xz` |      3.24 | ≥10.83 (1 trotempo) |             - |       ≥3.34x |             - |
| Komprimebla unuopa dosiero `.tar`      |      2.62 |  ≥8.67 (1 trotempo) | ≥6.09 (1 trotempo) |       ≥3.31x |        ≥2.33x |
| 2290 malpakitaj malgrandaj dosieroj        |      2.51 | ≥10.68 (2 trotempoj) | ≥6.49 (1 trotempo) |       ≥4.26x |        ≥2.59x |
| Finparta pliiĝo +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Meza pliiĝo +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
