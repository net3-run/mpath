Geometra meza kompara rezulto, bazita sur 9 hetrogenaj realaj maŝinoj (sama maŝino, sama frekvenco, determinisma `parity`-kontrolo pasita):

![bbb: akcelo de obfuskado kaj komparo de realmaŝina rendimento inter pluraj maŝinoj](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

La unuo por trapaso estas `MiB/s`; la unuo por rondira kodigo-dekodigo-ŝvelo estas `ns/op`:

| Ŝarĝaj bajtoj | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Akcelerfaktoro |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64            |             1454.0 |               146.8 |            42.0 |            415.7 |          9.90x |
| 512           |             4663.7 |               199.9 |           104.7 |           2442.4 |         23.33x |
| 1400          |             5030.4 |               203.2 |           265.4 |           6569.1 |         24.75x |

Resumo: terminala ŝtata maŝino kaj plurfaka uzado de kunhava pordo (geometra mezo):

| Indico                                      |         Meza mezurvaloro |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-analizo (200x60)              |              144.4 MiB/s |
| `bbb-term` Ekrandiferenco / ANSI-rendado    |        86.9 us / 63.1 us |
| `bbb-term` Klavpredikcia respondo           |               11.6 ns/op |
| `HioMpMux` Kunhava pordotransigo (4 sesioj) | 31.4 Kpps (31.81 us/pkt) |
| Loopback-klavapeno RTT (P50 / P95)          |           31.2 / 67.2 us |
| UDP pordointeramba migr-ŝanĝa ŝvelo         |                 260.9 us |
