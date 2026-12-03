Mikrobenchmark Criterion na jednom računalu (Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Propusnost podatkovne ravnine:

![Propusnost vruće staze podatkovne ravnine mpath-corea](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Jedinica u tablici je `GiB/s`; veća vrijednost je bolja:

| Opterećenje                                          | Propusnost |
| ------------------------ | ----: |
| Kodiranje i dekodiranje zaglavlja podatkovnog okvira |      19.93 |
| Ponovno sastavljanje 1 MiB iz četiri neuređena toka  |       6.99 |
| Oporavak SACK-om na 4 putanje uz 5% gubitka paketa   |       0.75 |

Po operaciji: kodiranje i dekodiranje zaglavlja okvira 60.8 ns, kodiranje i dekodiranje ACK-a 104.0 ns; 1k paketa u povratnoj petlji 1.07 ms (1.07 µs/paket).
