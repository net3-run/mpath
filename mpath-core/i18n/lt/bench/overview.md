Vienoje sistemoje atlikti Criterion mikrotestai (Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Duomenų plokštumos pralaidumas:

![mpath-core duomenų plokštumos karštojo vykdymo kelio pralaidumas](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Lentelės vienetai – `GiB/s`; kuo didesnė reikšmė, tuo geriau:

| Apkrova                                                      | Pralaidumas |
| ------------------------ | ----: |
| Duomenų kadro antraštės kodavimas ir dekodavimas             |       19.93 |
| 1 MiB keturių kelių ne eilės tvarka gautų duomenų surinkimas |        6.99 |
| SACK atkūrimas per 4 kelius esant 5 % paketų praradimui      |        0.75 |

Vienos operacijos trukmė: kadro antraštės kodavimas ir dekodavimas – 60.8 ns, ACK kodavimas ir dekodavimas – 104.0 ns; 1k paketų grįžtamojo ryšio testas – 1.07 ms (1.07 µs/paketui).
