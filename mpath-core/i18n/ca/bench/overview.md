Microbanc de proves Criterion en una sola màquina (Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rendiment del pla de dades:

![Rendiment de la ruta crítica del pla de dades de mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

A la taula, les unitats són `GiB/s`; com més gran, millor:

| Càrrega                                                       | Rendiment |
| ------------------------ | ----: |
| Codificació i descodificació de capçaleres de trames de dades |     19.93 |
| Reassemblatge fora d’ordre de quatre vies d’1 MiB             |      6.99 |
| Recuperació SACK amb un 5% de pèrdua de paquets en 4 rutes    |      0.75 |

Operacions individuals: codificació i descodificació de capçaleres de trames, 60.8 ns; codificació i descodificació d’ACK, 104.0 ns; bucle de retorn de 1k paquets, 1.07 ms (1.07 µs/paquet).
