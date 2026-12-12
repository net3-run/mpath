7 todellisen julkisen verkkolinkin yli (4-porttinen UDP-aggregointi, vertailukohteena `rsync`; aikakatkaisut lasketaan aikakatkaisun alarajana samaa geometrista keskiarvoa varten `≥`):

![msyncin monien isäntien julkisen verkon siirron suorituskykyvertailu](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testitilanne | msync (s) | rsync -a (s) | rsync -az (s) | Nopeutus suhteessa -a:han | Nopeutus suhteessa -az:aan |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Pakkaamaton yksittäinen tiedosto `.tar.xz` | 3.24 | ≥10.83 (1 aikakatkaisu) | - | ≥3.34x | - |
| Pakattavissa oleva yksittäinen tiedosto `.tar` | 2.62 | ≥8.67 (1 aikakatkaisu) | ≥6.09 (1 aikakatkaisu) | ≥3.31x | ≥2.33x |
| 2290 purkattua pientä tiedostoa | 2.51 | ≥10.68 (2 aikakatkaisua) | ≥6.49 (1 aikakatkaisu) | ≥4.26x | ≥2.59x |
| Loppuun lisätty +64 KiB | 1.74 | 4.52 | 4.16 | 2.60x | 2.39x |
| Keskelle lisätty +64 KiB | 1.42 | 4.08 | 3.74 | 2.88x | 2.64x |
