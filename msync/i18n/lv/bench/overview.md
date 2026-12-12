Šķērsojot 7 reālus publisko tīkla posmus (4 portu UDP apvienošana, salīdzinājumā ar `rsync`; pārsniegti laika posmi tiek ieskaitīti, izmantojot pārsnieguma zemāko robežu, aprēķinot tāda paša kalibra ģeometrisko vidējo `≥`):

![msync daudzu saimniekdatoru publiskā tīkla pārraides veiktspējas salīdzinājums](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Testa scenārijs | msync (s) | rsync -a (s) | rsync -az (s) | Paātrinājums salīdzinājumā ar -a | Paātrinājums salīdzinājumā ar -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Nesaspiežams viens fails `.tar.xz` | 3.24 | ≥10.83 (1 pārsniegums) | - | ≥3.34x | - |
| Saspiestams viens fails `.tar` | 2.62 | ≥8.67 (1 pārsniegums) | ≥6.09 (1 pārsniegums) | ≥3.31x | ≥2.33x |
| 2290 izpakotie mazi faili | 2.51 | ≥10.68 (2 pārsniegumi) | ≥6.49 (1 pārsniegums) | ≥4.26x | ≥2.59x |
| Beigu inkrementālais pieaugums +64 KiB | 1.74 | 4.52 | 4.16 | 2.60x | 2.39x |
| Vidusdaļas inkrementālais pieaugums +64 KiB | 1.42 | 4.08 | 3.74 | 2.88x | 2.64x |
