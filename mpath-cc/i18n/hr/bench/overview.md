Jednomašinski Criterion mikrobenchmark (Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Svaki uzorak dovršava jedno uvrstavanje ACK-a u red, jednu odluku o slanju i jednu vremensku oznaku slanja:

![Vrijeme pojedinačne odluke po režimima gušenja u mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Jedinica u tablici: `ns/op`, manja vrijednost je bolja:

| Režim     | Prosjek |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
