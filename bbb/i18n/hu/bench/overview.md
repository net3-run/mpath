A 9 heterogén fizikai gép (azonos gép, azonos órajel, sikeres determinisztikus `parity` ellenőrzés) alapján számított geometriai átlagos összehasonlító eredmény:

![bbb obfs gyorsítás és többgépes fizikai teljesítmény-összehasonlítás](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

A sávszélesség egysége `MiB/s`, a kettős irányú kódolási/bontási késleltetés egysége `ns/op`:

| Terhelés (bájt) | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Gyorsítási arány |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64              |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512             |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400            |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Terminál állapotgepező és megosztott port multiplexálás összefoglaló (geometriai átlag):

| Mutató                                              |          Mért átlagérték |
| ------------------------------- | -----------------------: |
| `bbb-term` VT elemzés (200x60)                      |              144.4 MiB/s |
| `bbb-term` képernyő-differencia / ANSI megjelenítés |        86.9 us / 63.1 us |
| `bbb-term` billentyűpredikciós válasz               |               11.6 ns/op |
| `HioMpMux` 4 munkamenet megosztott porttovábbítás   | 31.4 Kpps (31.81 us/pkt) |
| Hurok billentyű RTT (P50 / P95)                     |           31.2 / 67.2 us |
| UDP portváltású vándorlátswitchelési késleltetés    |                 260.9 us |
