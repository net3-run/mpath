Testzeitraum: 2026-12-01; Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latenz der Datenebene

Einheiten in der Tabelle: `ns`; kleiner ist besser. 1k-Paket-Loopback wird pro Paket gemittelt.

| Benchmark                                  | Durchschnitt |
| ------------------------ | ----------: |
| Kodierung/Dekodierung des Datenframekopfs  |         60.8 |
| Kodierung/Dekodierung des ACK-Frames       |        104.0 |
| 1k-Paket-Loopback (pro Paket)              |      1,067.6 |
| 1 MiB, 4-Wege-Out-of-Order-Reassemblierung |    139,725.3 |
| SACK-Recovery, 4 Pfade, 5 % Paketverlust   |  1,610,945.6 |

### Durchsatz der Datenebene

Einheiten in der Tabelle: `GiB/s`; größer ist besser.

| Benchmark                                  | Durchsatz |
| ------------------------ | ----: |
| Kodierung/Dekodierung des Datenframekopfs  |     19.93 |
| 1 MiB, 4-Wege-Out-of-Order-Reassemblierung |      6.99 |
| SACK-Recovery, 4 Pfade, 5 % Paketverlust   |      0.75 |

1k-Paket-Loopback: 0.94 Mpps.

### Testmethode

Jeder Benchmark wird unabhängig 3 Sekunden vorgeheizt, danach werden 100 Stichproben erfasst und der Mittelwert berechnet. Die Framekopf- und ACK-Kodierung/Dekodierung verwendet eine Nutzlast von 1300 Byte; die 4-Pfad-Recovery nutzt 5 % Paketverlust und 1,3 MB Gesamtumfang; die Out-of-Order-Reassemblierung verwendet eine 1-MiB-Nachricht, wobei jeder Block in zufälliger Reihenfolge eintrifft.

### Reproduktion

```sh
cargo bench -p mpath-core --bench core_hotpath
```
