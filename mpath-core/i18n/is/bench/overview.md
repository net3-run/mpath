Criterion-öríðurmæling á einni vél (Apple M2 Max (12 kjarna, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Miðlunargeta gagnaplansins:

![Miðlunargeta heitu slóðarinnar í gagnaplani mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Einingin í töflunni er `GiB/s`; hærra gildi er betra:

| Vinnuálag                                                    | Miðlunargeta |
| ------------------------ | ----: |
| Kóðun og afkóðun haus gagnaramma                             |        19.93 |
| Endursamsetning 1 MiB yfir fjórar leiðir við óraðaða móttöku |         6.99 |
| SACK-endurheimt á 4 leiðum við 5% pakkatap                   |         0.75 |

Stakar aðgerðir: kóðun/afkóðun rammahaus 60.8 ns, ACK-kóðun/afkóðun 104.0 ns; lykkjupróf með 1k pökkum 1.07 ms (1.07 µs á pakka).
