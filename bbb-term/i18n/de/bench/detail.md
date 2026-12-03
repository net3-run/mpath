Messzeitpunkt: 2026-12-01; Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-Parsing

Die Angaben in der Tabelle erfolgen in `MiB/s`; höhere Werte sind besser. Als Eingabe dient jeweils ein Frame eines 200×60-Bildschirms.

| Last                                            | Durchsatz |
| --------------------------- | -----: |
| Wiederholte SGR-Sequenzen                       |    1039.1 |
| Reines ASCII                                    |     700.3 |
| Gemischtes ANSI/UTF-8                           |     673.0 |
| Scrollen mit fortlaufender Ausgabe              |     507.5 |
| Reines CJK                                      |     315.8 |
| Gemischtes CJK                                  |     206.3 |
| Gemischtes ANSI/UTF-8 (mit gehaltenem Snapshot) |     662.9 |

### Diffs und Rendering

Die Angaben in der Tabelle erfolgen in `µs`; niedrigere Werte sind besser.

| Operation                                                | Mittelwert |
| ------------------------ | ----: |
| Diff-Kodierung                                           |      19.67 |
| Diff-Kodierung (mit Wiederverwendung des Schreibpuffers) |      19.90 |
| Diff-Rundlauf                                            |      51.40 |
| Diff-Dekodierung                                         |      30.39 |
| ANSI-Rendering                                           |      27.46 |
| Diff-Kodierung einer einzelnen Zelle                     |      0.419 |
| ANSI-Rendering einer einzelnen Zelle                     |      0.427 |
| Diff-Kodierung beim Scrollen                             |      1.383 |
| ANSI-Rendering beim Scrollen                             |      1.202 |

### Vorhersage und Zustandssynchronisation

Die Vorhersagewerte in der Tabelle sind in `ns` angegeben, alle übrigen in `µs`.

| Benchmark                                                            | Mittelwert |
| ---------------------- | ----: |
| Tastendruckvorhersage                                                |       44.2 |
| SSP-Wörterbuch-Diff-Kodierung                                        |      47.91 |
| Reassemblierung von SSP-Fragmenten in umgekehrter Reihenfolge, 280 B |      88.01 |

### Methodik

Beim VT-Parsing werden vorab generierte 200×60-Frames wiederholt eingespeist; abgedeckt werden reines ASCII, CJK, SGR und Scrollen mit fortlaufender Ausgabe. Diffs und Rendering werden jeweils für den vollständigen Bildschirm und für Änderungen einzelner Zellen gemessen. Bei der Vorhersage werden das Einreihen eines Tastendrucks in die Warteschlange und das lokale Echo gemessen. Bei SSP-Fragmenten werden die Komprimierung von 40 Frames und die Reassemblierung von 280 Byte in umgekehrter Reihenfolge gemessen.

### Reproduktion

```sh
cargo bench -p bbb-term --bench term_hotpath
```
