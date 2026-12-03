Evalueringstidspunkt: 2026-12-01; Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latens i dataplanet

Eininga i tabellen er `ns`, og lågare er betre; for 1k-pakke-loopback er resultatet fordelt per pakke.

| Referansemåling                                       | Gjennomsnitt |
| ------------------------ | ----------: |
| Koding og dekoding av datarammehovud                  |         60.8 |
| Koding og dekoding av ACK-rammer                      |        104.0 |
| Sending og mottak av 1k pakkar i loopback (per pakke) |      1,067.6 |
| Reassembling av 1 MiB i uorden over fire stiar        |    139,725.3 |
| SACK-gjenoppretting med 5% pakketap på 4 stiar        |  1,610,945.6 |

### Gjennomstrauming i dataplanet

Eininga i tabellen er `GiB/s`, og høgare er betre.

| Referansemåling                                | Gjennomstrauming |
| ------------------------ | ----: |
| Koding og dekoding av datarammehovud           |            19.93 |
| Reassembling av 1 MiB i uorden over fire stiar |             6.99 |
| SACK-gjenoppretting med 5% pakketap på 4 stiar |             0.75 |

1k-pakke-loopback er 0.94 Mpps.

### Evalueringsmetode

Kvar referansemåling blir varma opp separat i 3 sekund, og deretter blir det samla inn 100 prøver for å rekne ut gjennomsnittet. Koding og dekoding av rammehovud og ACK bruker ei nyttelast på 1300 byte; gjenoppretting over fire stiar har eit fast pakketap på 5% og ei totalmengd på 1.3 MB; uordna reassembling bruker ei melding på 1 MiB, og kvar blokk kjem fram i uorden.

### Reproduksjon

```sh
cargo bench -p mpath-core --bench core_hotpath
```
