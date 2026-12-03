Resultat från geometrisk medelvärdesjämförelse baserad på 9 heterogena fysiska enheter (samma enhet, samma frekvens, deterministisk `parity`-kontroll godkänd):

![bbb-obfs acceleration and multi-host real hardware performance comparison](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Genomströmningen anges i `MiB/s`, och rundtrippsfödkoderingslatens anges i `ns/op`:

| Payload (byte) | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Accelerationsfaktor |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |               9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |              23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |              24.75x |

Terminalstatmaskin och multiplexering av delade portar – sammanfattning (geometriskt medelvärde):

| Parameter                                  |          Mätt genomsnitt |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-parsning (200x60)            |              144.4 MiB/s |
| `bbb-term` skärmdifferens / ANSI-rendering |        86.9 us / 63.1 us |
| `bbb-term` tangentförutspåningsrespons     |               11.6 ns/op |
| `HioMpMux` 4-session delad portforwardning | 31.4 Kpps (31.81 us/pkt) |
| Loopback tangent RTT (P50 / P95)           |           31.2 / 67.2 us |
| UDP-låtens vid portväxel under roaming     |                 260.9 us |
