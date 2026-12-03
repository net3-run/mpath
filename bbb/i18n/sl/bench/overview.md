Geometrično povprečje primerjalnih rezultatov na 9 heterogenih fizičnih strojih (isti stroj, ista frekvenca, uspešno deterministično preverjanje `parity`):

![Pospešitev obfuskacije bbb in primerjava zmogljivosti na več fizičnih gostiteljih](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Enota za prepustnost je `MiB/s`, enota za zakasnitev celotnega cikla kodiranja in dekodiranja pa `ns/op`:

| Bajti koristne obremenitve | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Pospešek |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                         |             1454.0 |               146.8 |            42.0 |            415.7 |    9.90x |
| 512                        |             4663.7 |               199.9 |           104.7 |           2442.4 |   23.33x |
| 1400                       |             5030.4 |               203.2 |           265.4 |           6569.1 |   24.75x |

Povzetek končnega avtomata terminala in multipleksiranja prek skupnih vrat (geometrično povprečje):

| Metrika                                              |      Izmerjeno povprečje |
| ------------------------------- | -----------------------: |
| `bbb-term` razčlenjevanje VT (200x60)                |              144.4 MiB/s |
| `bbb-term` razlike zaslona / upodabljanje ANSI       |        86.9 us / 63.1 us |
| `bbb-term` odziv napovedovanja pritiskov tipk        |               11.6 ns/op |
| `HioMpMux` posredovanje 4 sej prek skupnih vrat      | 31.4 Kpps (31.81 us/pkt) |
| RTT pritiska tipke v povratni zanki (P50 / P95)      |           31.2 / 67.2 us |
| Zakasnitev preklopa gostovanja UDP ob zamenjavi vrat |                 260.9 us |
