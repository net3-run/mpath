Geometriese gemiddelde vergelykingsresultate op basis van 9 heterogene fisiese maskies (selfde masien, selfde frekwensie, deterministiese `parity`-verifikasie slaag):

![bbb-obfuskasieversnelling en meerhost-fisiese-maskie-prestasievergelikking](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Deurputsnelheid in `MiB/s`, ronderik-kodeer/ontkode-vertraag in `ns/op`:

| Belastingbytes | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Versnelling |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |       9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |      23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |      24.75x |

Terminal-toestandmasjien en gedeelde-poort-multipeleksie-opsomming (geometriese gemiddelde):

| Indikateur                                    |        Gemete gemiddelde |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-ontleding (200x60)              |              144.4 MiB/s |
| `bbb-term` Skermskil / ANSI-weergawe          |        86.9 us / 63.1 us |
| `bbb-term` Toetsvoorspellingreaksie           |               11.6 ns/op |
| `HioMpMux` 4-sessie-gedeelde poort-voortstuur | 31.4 Kpps (31.81 us/pkt) |
| Loop-toets RTT (P50 / P95)                    |           31.2 / 67.2 us |
| UDP poortwissel-roaming-omskakelingsvertraag  |                 260.9 us |
