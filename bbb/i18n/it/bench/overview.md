Risultati del confronto in media geometrica su 9 macchine fisiche eterogenee (stessa macchina e frequenza, verifica `parity` deterministica superata):

![Confronto tra l'accelerazione obfs di bbb e le prestazioni reali su più host](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

L'unità di throughput è `MiB/s`, l'unità di latenza di codifica/decodifica round-trip è `ns/op`:

| Byte di carico | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Rapporto di accelerazione |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |                     9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |                    23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |                    24.75x |

Riepilogo del meccanismo a stati del terminale e della multiplexing della porta condivisa (media geometrica):

| Misura                                              |          Media effettiva |
| ------------------------------- | -----------------------: |
| Analisi VT `bbb-term` (200x60)                      |              144,4 MiB/s |
| Diff schermata / rendering ANSI `bbb-term`          |        86,9 us / 63,1 us |
| Risposta predittiva ai tasti `bbb-term`             |               11,6 ns/op |
| Inoltro di 4 sessioni su porta condivisa `HioMpMux` | 31,4 Kpps (31,81 us/pkt) |
| RTT loopback tasti (P50 / P95)                      |           31,2 / 67,2 us |
| Latenza di switch-over su nuova porta UDP           |                 260,9 us |
