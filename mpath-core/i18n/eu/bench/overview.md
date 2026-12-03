Makina bakarreko Criterion mikro-neurketa (Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Datu-planoaren emaria:

![mpath-core-ren datu-planoaren bide beroaren emaria](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Taulako unitatea `GiB/s` da; zenbat eta handiagoa, orduan eta hobea:

| Karga                                                       | Emaria |
| ------------------------ | ----: |
| Datu-markoaren goiburuaren kodeketa                         |  19.93 |
| 1 MiB-ko lau bideko desordenako birmuntatzea                |   6.99 |
| 4 bide eta %5 pakete-galera, SACK-en bidezko berreskuratzea |   0.75 |

Eragiketa bakarrean: marko-goiburuaren kodeketa 60.8 ns, ACK kodeketa 104.0 ns; 1k paketeren itzulbidea 1.07 ms (1.07 µs/pakete).
