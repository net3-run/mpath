Geometriskt gjennomsnitt for samanlikning basert på 9 heterogene faktiske maskinar (samma maskin, sama frekvens, deterministisk `parity`-kontroll bestått):

![bbb obfuskeringsakselerering og ytsejamfering på fleire maskinar](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Ytse er i `MiB/s`, medan rundreise-latens for koding/dekoding er i `ns/op`:

| Belaste byte | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Akselerasjonsforhold |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64           |             1454.0 |               146.8 |            42.0 |            415.7 |                9.90x |
| 512          |             4663.7 |               199.9 |           104.7 |           2442.4 |               23.33x |
| 1400         |             5030.4 |               203.2 |           265.4 |           6569.1 |               24.75x |

Samandrag av terminaltilstandsmaskin og multiplexing av delte portar (geometriskt gjennomsnitt):

| Indikator                                    |        Målt gjennomsnitt |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-parsing (200x60)               |              144.4 MiB/s |
| `bbb-term` skjermdifferanse / ANSI-rendering |        86.9 us / 63.1 us |
| `bbb-term` klaveprediksjon-respons           |               11.6 ns/op |
| `HioMpMux` 4-sesjonar deleportframsending    | 31.4 Kpps (31.81 us/pkt) |
| Loopback-klave RTT (P50 / P95)               |           31.2 / 67.2 us |
| UDP-portbyting-roamingskifte latens          |                 260.9 us |
