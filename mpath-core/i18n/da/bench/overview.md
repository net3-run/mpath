Criterion-mikrobenchmark på én maskine (Apple M2 Max (12 kerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Dataplanets gennemløb:

![Gennemløb på hot path i mpath-cores dataplan](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Tabellens enhed er `GiB/s`, og højere er bedre:

| Belastning                                       | Gennemløb |
| ------------------------ | ----: |
| Kodning og afkodning af datarammeheadere         |     19.93 |
| 1 MiB firevejs-genmontering af out-of-order-data |      6.99 |
| SACK-genopretning på 4 stier med 5 % pakketab    |      0.75 |

Pr. operation: kodning og afkodning af rammeheader 60.8 ns, kodning og afkodning af ACK 104.0 ns; loopback med 1k pakker 1.07 ms (1.07 µs/pakke).
