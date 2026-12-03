Microbenchmark Criterion su una singola macchina (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput del piano dati:

![Throughput dell'hot path del piano dati di mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

L'unità di misura nella tabella è `GiB/s`; valori maggiori sono migliori:

| Carico                                                      | Throughput |
| ------------------------ | ----: |
| Codifica/decodifica dell'intestazione dei frame di dati     |      19.93 |
| Riassemblaggio fuori ordine a quattro vie di 1 MiB          |       6.99 |
| Recupero SACK su 4 percorsi con perdita di pacchetti del 5% |       0.75 |

Singola operazione: codifica/decodifica dell'intestazione del frame 60.8 ns, codifica/decodifica ACK 104.0 ns; loopback di 1k pacchetti 1.07 ms (1.07 µs/pacchetto).
