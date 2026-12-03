Novērtēšanas laiks: 2026-12-01; Apple M2 Max (12 kodoli, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Datu plāna aizkave

Tabulā vienības `ns`, jo mazāks, jo labāks; 1k pakšu atpakaļceļš — vidēji uz vienu pakši.

| Bāzlīnija                                   |    Vidējais |
| ------------------------ | ----------: |
| Datu ietvuras virsotnes kodēšana–dekodēšana |        60.8 |
| ACK ietvuras kodēšana–dekodēšana            |       104.0 |
| 1k pakšu atpakaļceļš (uz vienu pakši)       |     1,067.6 |
| 1 MiB četru ceļu nesakārtota sastādīšana    |   139,725.3 |
| 4 ceļu 5 % pakšu zuduma SACK atjaunošana    | 1,610,945.6 |

### Datu plāna caurlaidība

Tabulā vienības `GiB/s`; jo lielāks, jo labāks.

| Bāzlīnija                                   | Caurlaidība |
| ------------------------ | ----: |
| Datu ietvuras virsotnes kodēšana–dekodēšana |       19.93 |
| 1 MiB četru ceļu nesakārtota sastādīšana    |        6.99 |
| 4 ceļu 5 % pakšu zuduma SACK atjaunošana    |        0.75 |

1k pakšu atpakaļceļš ir 0,94 Mpps.

### Novērtēšanas metode

Katra bāzlīnija neatkarīgi sildaies 3 sekundes, pēc tam tiek savākti 100 paraugi, no kuriem aprēķina vidējo. Ietvuras virsotnes un ACK kodēšanā–dekodēšanā izmantots 1300 baiņu krājums; četru ceļu atjaunošanā fiksēts 5 % pakšu zudums un 1,3 MB kopapjoms; nesakārtotā sastādīšanā izmantota 1 MiB ziņa, kurā katrs bloks nonāk nesakārtotā secībā.

### Reproducija

```sh
cargo bench -p mpath-core --bench core_hotpath
```
