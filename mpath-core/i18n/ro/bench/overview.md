Microbenchmark Criterion pe un singur sistem (Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput-ul planului de date:

![Throughput pe calea fierbinte a planului de date mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Unitatea din tabel este `GiB/s`; cu cât valoarea este mai mare, cu atât mai bine:

| Sarcină                                            | Debit |
| ------------------------ | ----: |
| Codificare/decodificare antet cadru de date        | 19.93 |
| Reasamblare 1 MiB pe 4 căi, în dezordine           |  6.99 |
| Recuperare SACK pe 4 căi cu 5% pierderi de pachete |  0.75 |

Per operație: codificare/decodificare antet cadru 60.8 ns, codificare/decodificare ACK 104.0 ns; 1k pachete în loopback 1.07 ms (1.07 µs/pachet).
