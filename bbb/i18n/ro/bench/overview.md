Rezultate ale comparării mediei geometrice, pe baza a 9 hosts reale heterogene (aceeași mașină, aceeași frecvență, verificare deterministă `parity` reușită):

![Compararea accelerării ofuscatului bbb cu performanța pe mai multe hosts reale](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Unitatea throughput-ului este `MiB/s`, iar unitatea latenței de codare/decodare round-trip este `ns/op`:

| Bytes de încărcare | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Raport de accelerare |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                 |             1454.0 |               146.8 |            42.0 |            415.7 |                9.90x |
| 512                |             4663.7 |               199.9 |           104.7 |           2442.4 |               23.33x |
| 1400               |             5030.4 |               203.2 |           265.4 |           6569.1 |               24.75x |

Rezumat mașină cu stări terminal și multiplexare port partajat (medie geometrică):

| Metrică                                        |           Medie măsurată |
| ------------------------------- | -----------------------: |
| `bbb-term` analiză VT (200x60)                 |              144.4 MiB/s |
| `bbb-term` diff ecran / randare ANSI           |        86.9 us / 63.1 us |
| `bbb-term` răspuns la predicție tastă          |               11.6 ns/op |
| `HioMpMux` forwardare port partajat, 4 sesiuni | 31.4 Kpps (31.81 us/pkt) |
| RTT tastă loopback (P50 / P95)                 |           31.2 / 67.2 us |
| Latență comutare roaming schimbare port UDP    |                 260.9 us |
