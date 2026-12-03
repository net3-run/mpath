Criterion-mikro-maatstawwe op ’n enkele masjien (Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Datavlak-deurset:

![Deurset van die mpath-core-datavlak se warmpad](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Eenhede in die tabel is `GiB/s`; hoe groter, hoe beter:

| Werkbelasting                                | Deurset |
| ------------------------ | ----: |
| Dataraamkop-enkodering/-dekodering           |   19.93 |
| 1 MiB vierweg-hersamestelling buite volgorde |    6.99 |
| SACK-herstel met 4 paaie en 5% pakketverlies |    0.75 |

Enkele bewerking: raamkop-enkodering/-dekodering 60.8 ns, ACK-enkodering/-dekodering 104.0 ns; 1k-pakketteruglus 1.07 ms (1.07 µs/pakket).
