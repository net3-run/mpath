Mikrobenchmark med Criterion på en enskild dator (Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Dataplanets genomströmning:

![Genomströmning på den kritiska vägen i mpath-cores dataplan](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Enheten i tabellen är `GiB/s`; högre värden är bättre:

| Arbetsbelastning                                               | Genomströmning |
| ------------------------ | ----: |
| Kodning/avkodning av dataramshuvuden                           |          19,93 |
| Återmontering av 1 MiB över fyra vägar vid paket i fel ordning |           6,99 |
| SACK-återställning på 4 vägar med 5 % paketförlust             |           0,75 |

Enstaka operationer: kodning/avkodning av ramhuvuden 60,8 ns, kodning/avkodning av ACK 104,0 ns; loopback med 1k paket 1,07 ms (1,07 µs/paket).
