Mikrobencan Criterion di mesin tunggal (Apple M2 Max (12 inti, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Throughput data-plane:

![Throughput jalur panas data-plane mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Unit dalam tabel `GiB/s`, semakin besar semakin baik:

| Beban                                  | Throughput |
| ------------------------ | ----: |
| Kodek header bingkai data              |      19.93 |
| Reassembly acak 4 jalur 1 MiB          |       6.99 |
| Pemulihan SACK 4 jalur 5% paket hilang |       0.75 |

Operasi tunggal: kodek header bingkai 60.8 ns, kodek ACK 104.0 ns; loopback 1k paket 1.07 ms (1.07 µs/paket).
