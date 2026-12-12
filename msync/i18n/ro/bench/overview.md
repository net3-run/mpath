Peste 7 grupuri de legături reale pe rețele publice (agregare UDP pe 4 porturi, comparativ cu `rsync`; legăturile cu depășire sunt incluse în media geometrică la aceeași bază, la limita inferioară a depășirii `≥`):

![Comparația performanței transferului pe rețea publică multi-host msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Scenariu de testare | msync (s) | rsync -a (s) | rsync -az (s) | Viteză relativă față de -a | Viteză relativă față de -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Fișier unic necomprimabil `.tar.xz` | 3.24 | ≥10.83 (1 depășire) | - | ≥3.34x | - |
| Fișier unic comprimabil `.tar` | 2.62 | ≥8.67 (1 depășire) | ≥6.09 (1 depășire) | ≥3.31x | ≥2.33x |
| 2290 de fișiere mici decomprimate | 2.51 | ≥10.68 (2 depășiri) | ≥6.49 (1 depășire) | ≥4.26x | ≥2.59x |
| Increment la final +64 KiB | 1.74 | 4.52 | 4.16 | 2.60x | 2.39x |
| Increment la mijloc +64 KiB | 1.42 | 4.08 | 3.74 | 2.88x | 2.64x |
