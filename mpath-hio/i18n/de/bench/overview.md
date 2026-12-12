Lokaler Loopback-Test (3 Implementierungen × 2 Szenarien): mpath erreicht im Vergleich zu QUIC insgesamt ca. das 1,5-fache (Durchsatz 1,68-fach, P50-RTT 1,38-fach), gegenüber TCP beträgt der Durchsatz 0,07-fach und das P50-RTT 1,45-fach.

![mpath-hio: End-to-End-Durchsatz und RTT im Vergleich zu Konkurrenzprodukten](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Vergleich mit Konkurrenzprodukten

### Durchsatz

Einheit in der Tabelle: `MiB/s`; je höher der Wert, desto besser:

| Implementierung  | Durchsatz | vs. mpath | vs. QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Round-Trip-Latenz

Einheit in der Tabelle: `µs`; je niedriger der Wert, desto besser. Format für den Vergleich mit QUIC/TCP: `P50-Verhältnis / P95-Verhältnis`:

| Implementierung  | P50 | P95 | vs. QUIC (P50/P95) | vs. TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interne Hot Paths

Microbenchmark mit Criterion auf einem einzelnen Rechner (Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Hot Paths für Zero-Copy und Seitenpool:

![mpath-hio: Laufzeit der Hot Paths für Zero-Copy und Speicherpool](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Einheit in der Tabelle: `ns/op`; je niedriger der Wert, desto besser:

| Pfad                    |   Mittelwert |
| ----------------------- | -----: |
| Gemeinsamer Zero-Copy-Pfad mit GRO, 44 Segmente    |  187,2 |
| Kopierpfad mit GRO, 44 Segmente          | 1590,4 |
| seal/open im Seitenpool, 1380 B   |  183,6 |
| heap-kopierter seal/open-Pfad, 1380 B |  179,3 |

UDP-Batchübertragung von 64 × 1380 B: 352,0 µs (239,3 MiB/s); TCP-Loopback-RTT: 37,2 µs; zeitgesteuertes Polling pro Sitzung: 11,5 bis 40,6 ns.

Die vollständigen Einzelwerte finden Sie am Ende des Dokuments unter „Detaillierte Leistungsbewertung".
