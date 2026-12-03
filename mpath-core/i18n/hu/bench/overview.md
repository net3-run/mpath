Egygépes Criterion-mikrobenchmark (Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Adatsíki átbocsátóképesség:

![Az mpath-core adatsíki forró útvonalának átbocsátóképessége](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

A táblázat mértékegysége `GiB/s`; minél nagyobb, annál jobb:

| Terhelés                                                             | Átbocsátóképesség |
| ------------------------ | ----: |
| Adatkeret-fejléc kódolása és dekódolása                              |             19.93 |
| 1 MiB újraösszeállítása négy útvonalról, sorrenden kívüli érkezéskor |              6.99 |
| SACK-alapú helyreállítás 4 útvonalon, 5% csomagvesztésnél            |              0.75 |

Egyedi műveletek: keretfejléc kódolása és dekódolása 60.8 ns, ACK kódolása és dekódolása 104.0 ns; 1k csomag visszahurkolási ideje 1.07 ms (1.07 µs/csomag).
