Penanda aras mikro Criterion pada mesin tunggal (Apple M2 Max (12 teras, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Daya salur satah data:

![Daya salur laluan panas satah data mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Unit dalam jadual ialah `GiB/s`, semakin tinggi semakin baik:

| Beban kerja                                           | Daya salur |
| ------------------------ | ----: |
| Pengekodan dan penyahkodan pengepala bingkai data     |      19.93 |
| Penyusunan semula luar tertib 1 MiB pada empat laluan |       6.99 |
| Pemulihan SACK 4 laluan dengan kehilangan paket 5%    |       0.75 |

Operasi tunggal: pengekodan dan penyahkodan pengepala bingkai 60.8 ns, pengekodan dan penyahkodan ACK 104.0 ns; gelung balik 1k paket 1.07 ms (1.07 µs/paket).
