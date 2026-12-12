Preko 7 stvarnih javnih mrežnih veza (agregacija 4 UDP priključka, usporedba s `rsync`; veze s prekoračenjem vremena ubrajaju se u geometrijski prosjek (isti kriterij) prema donjoj granici prekoračenja `≥`):

![Usporedba performansi javnog prijenosa alata msync na više računala](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Scenarij testa              | msync (s) |   rsync -a (s) | rsync -az (s) | Ubrzanje u odnosu na -a | Ubrzanje u odnosu na -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Nestlačiva pojedinačna datoteka `.tar.xz` |      3.24 | ≥10.83 (1 prekoračenje) |             - |       ≥3.34x |             - |
| Stlačiva pojedinačna datoteka `.tar`      |      2.62 |  ≥8.67 (1 prekoračenje) | ≥6.09 (1 prekoračenje) |       ≥3.31x |        ≥2.33x |
| 2290 raspakiranih malih datoteka        |      2.51 | ≥10.68 (2 prekoračenja) | ≥6.49 (1 prekoračenje) |       ≥4.26x |        ≥2.59x |
| Inkrement na kraju +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Inkrement u sredini +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
