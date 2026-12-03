Geometrisk gjennomsnitt av sammenligningsresultater fra 9 heterogene fysiske maskiner (samme maskin, samme frekvens, deterministisk `parity`-verifisering bestått):

![bbb-obfuskeringsakselerasjon og ytelsesjammenligning på flere fysiske vertsmaskiner](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Gjennomstrømning målt i `MiB/s`, rundtur-eks-/dekodingforsinkelser målt i `ns/op`:

| Byte i belastning | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Aksameleringsforhold |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                |             1454.0 |               146.8 |            42.0 |            415.7 |                9.90x |
| 512               |             4663.7 |               199.9 |           104.7 |           2442.4 |               23.33x |
| 1400              |             5030.4 |               203.2 |           265.4 |           6569.1 |               24.75x |

Oppsummering av terminalens tilsmaskin og multiplexing av delt port (geometrisk gjennomsnitt):

| Metrik                                            |        Målt gjennomsnitt |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-pars (200x60)                       |              144.4 MiB/s |
| `bbb-term` skjermdifferansiering / ANSI-rendering |        86.9 us / 63.1 us |
| `bbb-term` tastforutsigelsessvar                  |               11.6 ns/op |
| `HioMpMux` 4 samlinger, delt portframsending      | 31.4 Kpps (31.81 us/pkt) |
| Loopback-tast RTT (P50 / P95)                     |           31.2 / 67.2 us |
| UDP portbytte- og vandringsskiftingsforsinkelse   |                 260.9 us |
