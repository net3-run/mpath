Geometrijski prosjek usporedbe na temelju 9 heterogenih fizičkih uređaja (isti stroj, ista frekvencija, prolazna deterministička `parity` validacija):

![bbb ubrzanje obmjesnog sloja i usporedba stvarnih performanci na više domaćina](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Jedinica propusnosti je `MiB/s`, jedinica latencije kodiranja/dekodiranja po operaciji je `ns/op`:

| Bytevi opterećenja | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Omjer ubrzanja |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                 |             1454.0 |               146.8 |            42.0 |            415.7 |          9.90x |
| 512                |             4663.7 |               199.9 |           104.7 |           2442.4 |         23.33x |
| 1400               |             5030.4 |               203.2 |           265.4 |           6569.1 |         24.75x |

Sažetak terminalnih konačnih automata i multiplexinga zajedničke porte (geometrijski prosjek):

| Mjerna veličina                                      |        Izmjereni prosjek |
| ------------------------------- | -----------------------: |
| `bbb-term` VT interpretacija (200x60)                |              144.4 MiB/s |
| `bbb-term` razlika ekrana / ANSI renderiranje        |        86.9 us / 63.1 us |
| `bbb-term` predikcija odziva tipke                   |               11.6 ns/op |
| `HioMpMux` usmjeravanje 4 sesije na zajedničku portu | 31.4 Kpps (31.81 us/pkt) |
| RTT tipke u zaponi (P50 / P95)                       |           31.2 / 67.2 us |
| Latencija UDP promjene porte i roamanja              |                 260.9 us |
