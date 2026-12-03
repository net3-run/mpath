Mikrobenchmark Criterion na enem računalniku (Apple M2 Max (12 jeder, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Prepustnost podatkovne ravnine:

![Prepustnost vroče poti podatkovne ravnine mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Enota v tabeli je `GiB/s`; večja vrednost je boljša:

| Delovna obremenitev                                                   | Prepustnost |
| ------------------------ | ----: |
| Kodiranje in dekodiranje glav podatkovnih okvirjev                    |       19.93 |
| Ponovno sestavljanje 1 MiB po štirih poteh ob neurejenem vrstnem redu |        6.99 |
| Obnovitev s SACK pri 4 poteh in 5-odstotni izgubi paketov             |        0.75 |

Posamezna operacija: kodiranje in dekodiranje glave okvirja 60.8 ns, kodiranje in dekodiranje ACK 104.0 ns; 1k paketov v povratni zanki 1.07 ms (1.07 µs/paket).
