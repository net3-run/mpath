9 nehomogeninių fizininių mašinų (ta pati mašina, tas pats dažnis, deterministinis `parity` patikrinimas praeitas) geometrinio vidurkio palyginimo rezultatai:

![bbb obfuzavimo pagreitis ir daugiamašnių fizinio našumo palyginimas](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Pralaidumo vienetas – `MiB/s`, ten ir atgal kodavimo/dekodavimo uždelio vienetas – `ns/op`:

| Krovinio baitai | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Spartos santykis |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64              |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512             |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400            |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Terminalo būsenos automatas ir bendrų prievadų daugialigumas – suvestinė (geometrinis vidurkis):

| Rodiklis                                        |      Išmatuotas vidurkis |
| ------------------------------- | -----------------------: |
| `bbb-term` VT skaidymas (200x60)                |              144.4 MiB/s |
| `bbb-term` ekrano pokytis / ANSI atvaizdavimas  |        86.9 us / 63.1 us |
| `bbb-term` klavišų prognozavimo atsakas         |               11.6 ns/op |
| `HioMpMux` 4 sesijų bendro prievado perdavimas  | 31.4 Kpps (31.81 us/pkt) |
| Uždarosios kilpos klavišų RTT (P50 / P95)       |           31.2 / 67.2 us |
| UDP pėdseno prievado keitimo perjungimo uždelis |                 260.9 us |
