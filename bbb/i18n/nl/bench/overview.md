Geometrisch gemiddelde vergelijking op basis van 9 heterogene fysieke machines (zelfde machine, zelfde frequentie, deterministische `parity`-verificatie geslaagd):

![bbb obfuscatiesnelheid en prestaties op meerdere fysieke machines](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Doorvoersnelheid in `MiB/s`, round-trip codeer/decode-verblijftijd in `ns/op`:

| Belastingbytes | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Versnellingsfactor |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |              9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |             23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |             24.75x |

Overzicht terminalstatemachine en gedeelde poortmultiplexing (geometrisch gemiddelde):

| Meetwaarde                                   |       Gemeten gemiddelde |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-parsing (200x60)               |              144.4 MiB/s |
| `bbb-term` schermschil / ANSI-rendering      |        86.9 us / 63.1 us |
| `bbb-term` toetsvoorspellingsreactie         |               11.6 ns/op |
| `HioMpMux` 4-sessie gedeelde poortforwarding | 31.4 Kpps (31.81 us/pkt) |
| Loopback-toets RTT (P50 / P95)               |           31.2 / 67.2 us |
| UDP-poortwissel roaming-schakeltraagte       |                 260.9 us |
