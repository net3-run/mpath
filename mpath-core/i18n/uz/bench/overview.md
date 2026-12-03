Bitta kompyuterda Criterion mikrobenchmark sinovi (Apple M2 Max (12 yadro, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Ma'lumotlar tekisligi o'tkazuvchanligi:

![mpath-core ma'lumot qatlami issiq yo'l o'tkazuvchanligi](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Jadvaldagi birlik `GiB/s`, qancha katta bo'lsa, shuncha yaxshi:

| Yuk                                        | O'tkazuvchanlik |
| ------------------------ | ----: |
| Ma'lumot kadr sarlavhasi kodlash/dekodlash |           19.93 |
| 1 MiB to'rt yo'l tartibsiz qayta yig'ish   |            6.99 |
| 4 yo'l 5% paket yo'qotish SACK tiklash     |            0.75 |

Yakka amaliyot: kadr sarlavhasi kodlash/dekodlash 60.8 ns, ACK kodlash/dekodlash 104.0 ns; 1k paket halqa 1.07 ms (1.07 µs/paket).
