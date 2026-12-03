Mikrobenchmarky Criterion na jednom počítači (Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Propustnost datové roviny:

![Propustnost datové roviny mpath-core na kritické cestě](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Hodnoty v tabulce jsou uvedeny v `GiB/s`; čím vyšší, tím lepší:

| Zatížení                                                        | Propustnost |
| ------------------------ | ----: |
| Kódování a dekódování hlaviček datových rámců                   |       19.93 |
| Opětovné sestavení 1 MiB dat ze čtyř cest přijatých mimo pořadí |        6.99 |
| Obnova pomocí SACK na 4 cestách při 5% ztrátě paketů            |        0.75 |

Jednotlivé operace: kódování a dekódování hlavičky rámce 60,8 ns, kódování a dekódování ACK 104,0 ns; 1k paketů přes loopback 1,07 ms (1,07 µs/paket).
