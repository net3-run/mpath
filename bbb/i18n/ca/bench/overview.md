Resultats de la comparació mitjana geomètrica, basats en 9 màquines reals heterogenis (mateixa màquina, mateixa freqüència, validació `parity` determinista superada):

![Acceleració d'ofuscat de bbb i rendiment multi-amfitrió en màquines reals](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

La unitat de cabal és `MiB/s` i la latència deida i tornada de codificació/descodificació és `ns/op`:

| Bytes de càrrega | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Factor d'acceleració |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64               |             1454.0 |               146.8 |            42.0 |            415.7 |                9.90x |
| 512              |             4663.7 |               199.9 |           104.7 |           2442.4 |               23.33x |
| 1400             |             5030.4 |               203.2 |           265.4 |           6569.1 |               24.75x |

Resum de la màquina d'estat del terminal i la multiplexació de port compartit (mitjana geomètrica):

| Mètrica                                                   |         Mitjana mesurada |
| ------------------------------- | -----------------------: |
| `bbb-term` Anàlisi VT (200x60)                            |              144.4 MiB/s |
| `bbb-term` Diferència de pantalla / Renderitzat ANSI      |        86.9 us / 63.1 us |
| `bbb-term` Resposta predictiva de teclat                  |               11.6 ns/op |
| `HioMpMux` Transferència de port compartit amb 4 sessions | 31.4 Kpps (31.81 us/pkt) |
| RTT de teclat en bucle (P50 / P95)                        |           31.2 / 67.2 us |
| Latència de canvi de port UDP per a roaming               |                 260.9 us |
