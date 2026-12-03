Vergleichsergebnisse als geometrisches Mittel auf Basis von 9 heterogenen Echtgeräten (gleiche Maschine, gleiche Taktfrequenz, deterministischer `parity`-Check bestanden):

![bbb Verschlüsselungsbeschleunigung und Multi-Host-Echtgeräteleistung](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Durchsatz in `MiB/s`, Hin-/Rückweg-Codedezoder-Latenz in `ns/op`:

| Ladung (Byte) | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Beschleunigungsfaktor |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64            |             1454.0 |               146.8 |            42.0 |            415.7 |                 9.90x |
| 512           |             4663.7 |               199.9 |           104.7 |           2442.4 |                23.33x |
| 1400          |             5030.4 |               203.2 |           265.4 |           6569.1 |                24.75x |

Zusammenfassung der Terminal-Zustandsmaschine und des Shared-Port-Multiplexings (geometrisches Mittel):

| Kenngröße                                       |    gemessener Mittelwert |
| ------------------------------- | -----------------------: |
| `bbb-term` VT-Parsing (200x60)                  |              144.4 MiB/s |
| `bbb-term` Bildschirmdifferenz / ANSI-Rendering |        86.9 us / 63.1 us |
| `bbb-term` Tasten-Prädiktionsantwort            |               11.6 ns/op |
| `HioMpMux` 4-Session-Shared-Port-Weiterleitung  | 31.4 Kpps (31.81 us/pkt) |
| Loopback-Tasten-RTT (P50 / P95)                 |           31.2 / 67.2 us |
| UDP-Portwechsel-Roaming-Schaltlatenz            |                 260.9 us |
