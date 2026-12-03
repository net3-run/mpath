Criterion-microbenchmark op één machine (Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Data-plane doorvoer:

![mpath-core data-plane hot-path doorvoer](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Eenheden in de tabel `GiB/s`, hoe hoger hoe beter:

| Werkbelasting                            | Doorvoer |
| ------------------------ | ----: |
| Coderen/decoderen data-framekop          |    19,93 |
| 1 MiB vierweg out-of-order hergroepering |     6,99 |
| 4-pad 5% pakketverlies SACK-herstel      |     0,75 |

Enkele bewerking: coderen/decoderen framekop 60,8 ns, ACK coderen/decoderen 104,0 ns; 1k-pakket loopback 1,07 ms (1,07 µs/pakket).
