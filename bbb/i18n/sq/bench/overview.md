Rezultatet e krahasimit me mesatar gjeometrik, bazuar në 9 makina reale heterogjene (makinë e njëjtë, frekuencë e njëjtë; verifikimi i determinist i `parity` i kaluar):

![Krahasimi i shpejtësimit të masqerimit bbb dhe performancës reale me shumë makina](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Njësia e tërregjeshmësisë është `MiB/s`, njësia e vonesës së kodimit/dekodimit me kthim është `ns/op`:

| Byte e ngarkimit | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Raporti i shpejtësimi |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64               |             1454.0 |               146.8 |            42.0 |            415.7 |                 9.90x |
| 512              |             4663.7 |               199.9 |           104.7 |           2442.4 |                23.33x |
| 1400             |             5030.4 |               203.2 |           265.4 |           6569.1 |                24.75x |

Përmbledhja e mashinës së gjendjes së terminalit dhe shumësillimit të portave të përbashkëta (mesatar gjeometrik):

| Treguesi                                               |        Mesatarja e matur |
| ------------------------------- | -----------------------: |
| `bbb-term` Analiza VT (200x60)                         |              144.4 MiB/s |
| `bbb-term` Dallimi i ekranit / Renderimi ANSI          |        86.9 us / 63.1 us |
| `bbb-term` Përgjigja parashikuese e premtave           |               11.6 ns/op |
| `HioMpMux` 4 seanca transferimi portash të përbashkëta | 31.4 Kpps (31.81 us/pkt) |
| RTT i premtave në unazë (P50 / P95)                    |           31.2 / 67.2 us |
| Vonesa e ndërrimit të portit me udhëtim UDP            |                 260.9 us |
