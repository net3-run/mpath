Yhden koneen Criterion-mikrobenchmark (Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Datatason läpimeno:

![mpath-core:n datatason kuumapolun läpimeno](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Taulukon yksikkönä `GiB/s`; suurempi arvo on parempi:

| Kuorma                                                         | Läpimeno |
| ------------------------ | ----: |
| Datakehyksen otsakkeen koodaus ja purku                        |    19.93 |
| 1 MiB:n uudelleenkokoaminen neljältä polulta epäjärjestyksessä |     6.99 |
| SACK-palautus neljällä polulla ja 5 %:n pakettihäviöllä        |     0.75 |

Yksittäinen operaatio: kehyksen otsakkeen koodaus ja purku 60.8 ns, ACK:n koodaus ja purku 104.0 ns; 1k paketin loopback-testi 1.07 ms (1.07 µs/paketti).
