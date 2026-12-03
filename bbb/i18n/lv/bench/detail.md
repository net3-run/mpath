Novērtēšanas laiks: 2026-11-27T14:40:36.140Z; visi saimniekdatori ir izgājuši deterministiskā rezultāta pirkstu nospieduma `parity` validāciju.

### Fiziskās iekārtas vide un validācijas pirkstu nospiedumi

| Saimniekdators | Sistēmas arhitektūra | Procesors                                                                 | Obfs Parity        | Term Parity        |
| ------- | --------------- | ------------------------------------------------------------------------- | ------------------ | ------------------ |
| `c1`           | linux/x86_64         | AMD EPYC Processor (with IBPB)                                            | `8149652f7cd0a744` | `40b048265b95bb14` |
| `c2`           | linux/x86_64         | AMD EPYC Processor (with IBPB)                                            | `8149652f7cd0a744` | `40b048265b95bb14` |
| `c3`           | linux/x86_64         | AMD EPYC Processor (with IBPB)                                            | `8149652f7cd0a744` | `40b048265b95bb14` |
| `local`        | linux/x86_64         | AMD RYZEN AI MAX+ 395 w/ Radeon 8060S                                     | `8149652f7cd0a744` | `40b048265b95bb14` |
| `m2`           | macos/aarch64        | Apple M2 Max                                                              | `8149652f7cd0a744` | `40b048265b95bb14` |
| `n1`           | linux/aarch64        | linux-aarch64                                                             | `8149652f7cd0a744` | `40b048265b95bb14` |
| `s1`           | linux/x86_64         | AMD EPYC 7452 32-Core Processor                                           | `8149652f7cd0a744` | `40b048265b95bb14` |
| `sea`          | linux/x86_64         | Intel(R) Xeon(R) Platinum 8269CY CPU @ 2.50GHz                            | `8149652f7cd0a744` | `40b048265b95bb14` |
| `warm`         | windows/aarch64      | ARMv8 (64-bit) Family 8 Model 805 Revision D0E, Qualcomm Technologies Inc | `8149652f7cd0a744` | `40b048265b95bb14` |

### Obfs sūtīšanas un saņemšanas un AES-128-GCM salīdzinājuma sīki

Mērvienības: caurlaidība `MiB/s`, vienas pakas iepakojuma + atpakojuma aizkāpe `ns`.

| Saimniekdators | Baiņu skaits | Obfs (MiB/s) | AES-GCM (MiB/s) | Obfs (ns) | AES-GCM (ns) | Paātrinājuma koeficients |
| ------- | -----: | -----------: | --------------: | --------: | -----------: | ------: |
| `c1`           |           64 |       1417.5 |           341.5 |      43.1 |        178.7 |                    4.15x |
| `c1`           |          512 |       4132.8 |           492.3 |     118.2 |        991.8 |                    8.39x |
| `c1`           |         1400 |       5525.6 |           513.0 |     241.6 |       2602.5 |                   10.77x |
| `c2`           |           64 |        965.8 |           244.5 |      63.2 |        249.7 |                    3.95x |
| `c2`           |          512 |       3132.1 |           355.7 |     155.9 |       1372.8 |                    8.81x |
| `c2`           |         1400 |       3888.0 |           376.5 |     343.4 |       3546.4 |                   10.33x |
| `c3`           |           64 |       1371.6 |           303.3 |      44.5 |        201.2 |                    4.52x |
| `c3`           |          512 |       4301.1 |           485.9 |     113.5 |       1005.0 |                    8.85x |
| `c3`           |         1400 |       5757.2 |           502.4 |     231.9 |       2657.5 |                   11.46x |
| `local`        |           64 |       2991.9 |           592.1 |      20.4 |        103.1 |                    5.05x |
| `local`        |          512 |      11484.1 |           796.3 |      42.5 |        613.2 |                   14.42x |
| `local`        |         1400 |      21765.2 |           809.6 |      61.3 |       1649.2 |                   26.88x |
| `m2`           |           64 |       3401.6 |            50.7 |      17.9 |       1204.8 |                   67.14x |
| `m2`           |          512 |       9834.1 |            84.3 |      49.6 |       5789.2 |                  116.60x |
| `m2`           |         1400 |      12246.7 |            81.5 |     109.0 |      16386.8 |                  150.30x |
| `n1`           |           64 |       1027.7 |            22.2 |      59.4 |       2748.7 |                   46.29x |
| `n1`           |          512 |       3280.6 |            33.6 |     148.8 |      14521.1 |                   97.55x |
| `n1`           |         1400 |       3704.2 |            33.3 |     360.4 |      40135.1 |                  111.34x |
| `s1`           |           64 |       1048.5 |           287.2 |      58.2 |        212.5 |                    3.65x |
| `s1`           |          512 |       4880.0 |           517.2 |     100.1 |        944.0 |                    9.43x |
| `s1`           |         1400 |       6099.6 |           539.7 |     218.9 |       2473.9 |                   11.30x |
| `sea`          |           64 |       1109.5 |           270.7 |      55.0 |        225.4 |                    4.10x |
| `sea`          |          512 |       3282.4 |           394.2 |     148.8 |       1238.7 |                    8.33x |
| `sea`          |         1400 |       3882.7 |           402.0 |     343.9 |       3320.9 |                    9.66x |
| `warm`         |           64 |       1271.0 |            24.2 |      48.0 |       2522.3 |                   52.52x |
| `warm`         |          512 |       3158.7 |            13.0 |     154.6 |      37492.5 |                  242.60x |
| `warm`         |         1400 |        713.2 |            12.8 |    1872.1 |     104221.7 |                   55.67x |

### Termināla stāvokļu mašīnas attēlošanas sīki

Mērvienības: VT izpēles caurlaidība `MiB/s`, izpēles/atšķirības/attēlošanas aizkāpe `us`, lokālās taustiņa prognoze `ns`.

| Saimniekdators | VT izpēle (MiB/s) | VT izpēle (us) | Diff (us) | ANSI attēlošana (us) | Prognoze (ns) |
| ------- | --------------: | -----------: | --------: | -------------: | --------: |
| `c1`           |             139.0 |         2031.1 |     64.27 |                53.41 |          11.6 |
| `c2`           |             111.0 |         2543.1 |     82.42 |                73.25 |          14.1 |
| `c3`           |             117.8 |         2395.4 |     64.86 |                54.45 |          10.8 |
| `local`        |             467.9 |          603.3 |     23.96 |                24.77 |           3.8 |
| `m2`           |             338.3 |          834.3 |     38.29 |                35.81 |           5.3 |
| `n1`           |             166.9 |         1690.8 |     64.26 |                68.22 |          11.7 |
| `s1`           |             142.7 |         1978.4 |    136.88 |                51.81 |          10.6 |
| `sea`          |             115.9 |         2436.3 |    242.15 |                79.90 |          14.1 |
| `warm`         |              34.4 |         8199.2 |    422.23 |               297.11 |          61.1 |

### Kopīgo portu atkārtotas izmantošanas un atpakaļslēgšanās pārcelšanās sīki

Mērvienības: atkārtotas izmantošanas pārraides ātrums `Kpps`, vienas pakas izpildes laiks `us/pkt`, taustiņa RTT un porta maiņas pārcelšanās laiks `us`.

| Saimniekdators | 4 sesiju pārraide (Kpps) | Vienas pakas izpildes laiks (us) | RTT P50 (us) | RTT P95 (us) | Pārcelšanās pārslēgšanās (us) |
| ------- | ---------------: | ------------: | -----------: | -----------: | ------------: |
| `c1`           |                     43.2 |                            23.15 |         23.3 |         48.3 |                         244.5 |
| `c2`           |                     28.3 |                            35.36 |         38.8 |         65.2 |                         333.8 |
| `c3`           |                     44.8 |                            22.33 |         23.1 |         35.1 |                         263.3 |
| `local`        |                     87.7 |                            11.40 |          8.3 |          9.3 |                          79.5 |
| `m2`           |                     47.1 |                            21.24 |         28.3 |         42.0 |                         201.7 |
| `n1`           |                     29.6 |                            33.79 |         29.6 |         51.7 |                         238.5 |
| `s1`           |                     49.0 |                            20.41 |         22.1 |         36.0 |                         151.5 |
| `sea`          |                     19.1 |                            52.36 |         35.1 |       1309.3 |                         208.8 |
| `warm`         |                      4.8 |                           208.50 |        245.4 |        264.2 |                        2157.4 |

### Atkārtošana un pamata dati

```sh
bun bbb/bench/bench.js --all
```

Pamata dati: [bbb/bench/data](https://atomgit.com/net3/mpath/tree/main/bbb/bench/data).
