Matokeo ya ulinganisho wa wastani wa jiometri kulingana na vifaa halisi 9 vya aina tofauti (kifaa kimoja, ura sawa, ukaguzi wa uamri wa `parity` umepita)：

![bbb: kasi ya kicheko na ulinganisho wa ufanisi wa vifaa halisi vya mizunguko nyingi](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Kipimo cha mtiririko ni `MiB/s`, kipimo cha uchelewusho wa mzunguko wote wa upiga-tambuli ni `ns/op`：

| baiti za mzigo | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | uwiano wa kasi |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |          9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |         23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |         24.75x |

Muhtasari wa mashine hali ya kiini na umonoleo wa port ya pamoja (wastani wa jiometri)：

| kiashiria                                               | wastani wa kipimo cha uhalisia |
| ------------------------------- | -----------------------: |
| `bbb-term` uchambuzi wa VT (200x60)                     |                    144.4 MiB/s |
| `bbb-term` tofauti za skrini / mchoro wa ANSI           |              86.9 us / 63.1 us |
| `bbb-term` jibu la kutabiri tozi                        |                     11.6 ns/op |
| `HioMpMux` usafirishaji wa port ya pamoja ya mikutano 4 |       31.4 Kpps (31.81 us/pkt) |
| RTT ya tozi ya mzunguko (P50 / P95)                     |                 31.2 / 67.2 us |
| Uchelewusho wa kubadilisha port ya uhamiaji wa UDP      |                       260.9 us |
