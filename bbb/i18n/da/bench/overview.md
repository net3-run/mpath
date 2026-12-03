Geometrisk middelværdi af sammenligningsresultater baseret på 9 heterogene fysiske maskiner (samme maskin, samme frekvens, deterministisk `parity`-kontrol bestået):

![bbb-obfuskationsacceleration og fler-maskine fysiske ydeevnesammenligning](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Gennemstrømning måles i `MiB/s`, tovejs kod/decode-latens måles i `ns/op`:

| Belastningsbyte | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Accelerationsfaktor |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64              |             1454.0 |               146.8 |            42.0 |            415.7 |               9.90x |
| 512             |             4663.7 |               199.9 |           104.7 |           2442.4 |              23.33x |
| 1400            |             5030.4 |               203.2 |           265.4 |           6569.1 |              24.75x |

Terminal tilstandsmaskine og delt port multiplexing – opsummering (geometrisk middelværdi):

| Målepunkter                                 |         Målt middelværdi |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-parsing (200x60)              |              144.4 MiB/s |
| `bbb-term` skærmdiff / ANSI-rendering       |        86.9 us / 63.1 us |
| `bbb-term` tastforudsigelsesrespons         |               11.6 ns/op |
| `HioMpMux` 4 sessions – delt portforwarding | 31.4 Kpps (31.81 us/pkt) |
| Loopback-tast RTT (P50 / P95)               |           31.2 / 67.2 us |
| UDP portskifte ved roaming – latens         |                 260.9 us |
