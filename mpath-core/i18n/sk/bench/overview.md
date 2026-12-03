Mikrobenchmark Criterion na jednom počítači (Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Priepustnosť dátovej roviny:

![Priepustnosť výkonnostne kritickej cesty dátovej roviny mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Jednotkou v tabuľke je `GiB/s`, čím vyššia hodnota, tým lepšie:

| Záťaž                                                    | Priepustnosť |
| ------------------------ | ----: |
| Kódovanie a dekódovanie hlavičky dátového rámca          |        19.93 |
| Opätovné zostavenie 1 MiB zo 4 ciest pri zmenenom poradí |         6.99 |
| Obnova SACK pri 4 cestách a 5 % strate paketov           |         0.75 |

Jedna operácia: kódovanie a dekódovanie hlavičky rámca 60.8 ns, kódovanie a dekódovanie ACK 104.0 ns; spätná slučka s 1k paketmi 1.07 ms (1.07 µs/paket).
