Venas mašinas Criterion mikrobeņšs (Apple M2 Max (12 kodolu, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Datu plāna caurlaides:

![mpath-core datu plāna karā ceļā caurlaides](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Tabulā vienības `GiB/s`, lielāks ir labāk:

| Slodze                                   | Caurlaides |
| ------------------------ | ----: |
| Datu kadra galvenes kodēšana/dekodēšana  |      19,93 |
| 1 MiB četrceļu nekārtota pārorganizēšana |       6,99 |
| 4 ceļi, 5 % pakšu zudumi, SACK atgūšana  |       0,75 |

Vientīnas operācijas: kadra galvenes kodēšana/dekodēšana 60,8 ns, ACK kodēšana/dekodēšana 104,0 ns; 1k pakšu apakšgaita 1,07 ms (1,07 µs/pakotne).
