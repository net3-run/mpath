Výsledky srovnání (geometrický průměr) založené na 9 heterogenních fyzických strojích (stejný stroj, stejná frekvence; deterministická kontrola `parity` splněna):

![bbb – srovnání akcelerace obfuskace a výkonu na více fyzických strojích](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Jednotka throughputu je `MiB/s`, jednotka zpoždění kodování/dekódování tam a zpět je `ns/op`:

| Bajty zatížení | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Poměr zrychlení |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |           9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |          23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |          24.75x |

Souhrn stavového automatu terminálu a multiplexování sdíleného portu (geometrický průměr):

| Metrika                                             | Průměrná naměřená hodnota |
| ------------------------------- | -----------------------: |
| `bbb-term` analýza VT (200x60)                      |               144.4 MiB/s |
| `bbb-term` rozdíly obrazovky / vykreslování ANSI    |         86.9 us / 63.1 us |
| `bbb-term` odezva na predikci kláves                |                11.6 ns/op |
| `HioMpMux` přeposílání sdíleného portu pro 4 relace |  31.4 Kpps (31.81 us/pkt) |
| RTT kláves v smyčce (P50 / P95)                     |            31.2 / 67.2 us |
| Zpoždění přepojení při roamingu s výměnou portu UDP |                  260.9 us |
