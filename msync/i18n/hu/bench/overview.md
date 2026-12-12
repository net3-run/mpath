7 valódi nyilvános hálózati kapcsolaton végzett teszt (4 portos UDP-aggregáció, az `rsync`-szel való összehasonlítás; a túlidőzött kapcsolatok a túlidőzés alsó határértéke alapján kerülnek be a hasonló módszertani feltételek mellett számított mértani átlagba, `≥`):

![Az msync többgazdás nyilvános hálózati átviteli teljesítményének összehasonlítása](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Teszthelyzet | msync (s) | rsync -a (s) | rsync -az (s) | -a-hoz képesti gyorsulás | -az-hoz képesti gyorsulás |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Összenyomhatatlan egyetlen `.tar.xz` fájl | 3.24 | ≥10.83 (1 túlidő) | - | ≥3.34x | - |
| Összenyomható egyetlen `.tar` fájl | 2.62 | ≥8.67 (1 túlidő) | ≥6.09 (1 túlidő) | ≥3.31x | ≥2.33x |
| 2290 kicsomagolt kis fájl | 2.51 | ≥10.68 (2 túlidő) | ≥6.49 (1 túlidő) | ≥4.26x | ≥2.59x |
| Végén hozzáadott +64 KiB-increment | 1.74 | 4.52 | 4.16 | 2.60x | 2.39x |
| Középen hozzáadott +64 KiB-increment | 1.42 | 4.08 | 3.74 | 2.88x | 2.64x |
