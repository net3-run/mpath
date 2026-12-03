Geometricu meðaltal af samanburðarútkomum frá 9 ólíkum raunvélum (sama vélin, sama tíðnin, ákvæmd `parity` athugun loksins):

![Samanburður á bbb-hulunhraðun og framkvæmdaþróun á mörgum raunvélum](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Gæsl í `MiB/s`, farskila (kóðun/afkóðun) seinkun í `ns/op`:

| Hleðslustærð (býtur) | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Hraðunarhlutfall |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                   |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512                  |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400                 |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Samantekt: staðavél í endurita og margra notkun deilda gáta (geometricu meðaltal):

| Mælikvarði                             |            Mælt meðaltal |
| ------------------------------- | -----------------------: |
| `bbb-term` VT greining (200x60)        |              144.4 MiB/s |
| `bbb-term` skjaskróð / ANSI færiburður |        86.9 us / 63.1 us |
| `bbb-term` þægindaspá viðbrögð         |               11.6 ns/op |
| `HioMpMux` 4 samfélög deild gatagerð   | 31.4 Kpps (31.81 us/pkt) |
| Hliðrunar-þægindi RTT (P50 / P95)      |           31.2 / 67.2 us |
| UDP gatagerð ferðamunur seinkun        |                 260.9 us |
