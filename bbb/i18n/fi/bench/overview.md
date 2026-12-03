Geometrinen keskiarvovertailu 9 heterogeenisen fyysisen koneen perusteella (sama kone, sama taajuus, deterministinen `parity`-tarkistus läpäisty):

![bbb-piilotuksen kiihdytys ja usean isännän fyysisten laitteiden suorituskykyvertailu](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Siirtonopeuden yksikkö on `MiB/s` ja koodaus/purku -kiertoviiveen yksikkö on `ns/op`:

| Kuorman koko (B) | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Kiihdytyskerroin |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64               |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512              |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400             |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Päätteen tilakkone ja jaetun portin multiplexointi – yhteenveto (geometrinen keskiarvo):

| Mittari                                      |        Mitattu keskiarvo |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-tulkinta (200x60)              |              144.4 MiB/s |
| `bbb-term` ruudun ero / ANSI-renderöinti     |        86.9 us / 63.1 us |
| `bbb-term` näppäimen ennustava vaste         |               11.6 ns/op |
| `HioMpMux` 4 istunnon jaetun portin reititys | 31.4 Kpps (31.81 us/pkt) |
| Loopback-näppäimen RTT (P50 / P95)           |           31.2 / 67.2 us |
| UDP-portin roaming-vaihdon viive             |                 260.9 us |
