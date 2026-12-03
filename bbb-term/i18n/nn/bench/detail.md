Måletidspunkt: 2026-12-01; Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-parsing

Eininga i tabellen er `MiB/s`, høgare er betre; alle inndata er éi ramme frå ein 200×60-skjerm.

| Last                                    | Gjennomstrøyming |
| --------------------------- | -----: |
| Repetert SGR                            |           1039.1 |
| Rein ASCII                              |            700.3 |
| Blanda ANSI/UTF-8                       |            673.0 |
| Rullande skjermflaum                    |            507.5 |
| Rein CJK                                |            315.8 |
| Blanda CJK                              |            206.3 |
| Blanda ANSI/UTF-8 (med halden snapshot) |            662.9 |

### Diff og rendering

Eininga i tabellen er `µs`, lågare er betre.

| Operasjon                                   | Gjennomsnitt |
| ------------------------ | ----: |
| Diff-koding                                 |        19.67 |
| Diff-koding (skriving med gjenbrukt buffer) |        19.90 |
| Diff-rundtur                                |        51.40 |
| Diff-dekoding                               |        30.39 |
| ANSI-rendering                              |        27.46 |
| Diff-koding for éi celle                    |        0.419 |
| ANSI-rendering for éi celle                 |        0.427 |
| Diff-koding ved rulling                     |        1.383 |
| ANSI-rendering ved rulling                  |        1.202 |

### Prediksjon og tilstandssynkronisering

Eininga for prediksjon i tabellen er `ns`, dei øvrige einingane er `µs`.

| Benchmark                                             | Gjennomsnitt |
| ---------------------- | ----: |
| Tastetrykkprediksjon                                  |         44.2 |
| SSP-ordbokdiff-koding                                 |        47.91 |
| SSP-fragmentrekonstruksjon i omvend rekkefølgje 280 B |        88.01 |

### Målemetode

VT-parsing blir fôra gjentekne gonger med førehandsgenererte 200×60-rammer, og dekkjer rein ASCII, CJK, SGR og rullande skjermflaum; diff og rendering blir målt kvar for seg på full skjerm og på omskriving av éi celle; prediksjon måler eitt tastetrykk som blir lagt i kø, og lokalt ekko; SSP-fragmentering måler komprimering av 40 rammer og rekonstruksjon av 280 byte i omvend rekkefølgje.

### Reproduksjon

```sh
cargo bench -p bbb-term --bench term_hotpath
```
