9 heterogeense reaalse seadme (sama seade, sama sagedus, deterministlik `parity` kontroll läbis) alusel saadud geomeetrilise keskmise võrdluse tulemused:

![bbb obfuskeeringu kiirendus ja mitme hosti tegeliku seadme jõudluse võrdlus](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Läbivõime ühik on `MiB/s`, ringreisi kodeerija-dekodeerija latentsus on `ns/op`:

| Koormus (baiti) | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Kiirenduskoefitsient |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64              |             1454.0 |               146.8 |            42.0 |            415.7 |                9.90x |
| 512             |             4663.7 |               199.9 |           104.7 |           2442.4 |               23.33x |
| 1400            |             5030.4 |               203.2 |           265.4 |           6569.1 |               24.75x |

Lõppterminali olekumasin ja jagatud portide multiplexeri kokkuvõte (geomeetriline keskmine):

| Indikaator                                          |        Mõõdetud keskmine |
| ------------------------------- | -----------------------: |
| `bbb-term` VT parsimine (200x60)                    |              144.4 MiB/s |
| `bbb-term` ekraanide vahe / ANSI renderdus          |        86.9 us / 63.1 us |
| `bbb-term` klahviprognnoos vastus                   |               11.6 ns/op |
| `HioMpMux` 4 sessiooni jagatud portide edasiühendus | 31.4 Kpps (31.81 us/pkt) |
| Loopback klahvi RTT (P50 / P95)                     |           31.2 / 67.2 us |
| UDP porte vahetamise lülituse latentsus             |                 260.9 us |
