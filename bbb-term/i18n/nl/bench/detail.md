Benchmark uitgevoerd op: 2026-12-01; Apple M2 Max (12 kernen, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-parseren

De eenheid in de tabel is `MiB/s`; hoger is beter. Alle invoer bestaat uit één frame van een 200×60-scherm.

| Werklast                                        | Doorvoer |
| --------------------------- | -----: |
| Herhaalde SGR                                   |   1039.1 |
| Alleen ASCII                                    |    700.3 |
| Gemengde ANSI/UTF-8                             |    673.0 |
| Scrollen met schermvullende uitvoer             |    507.5 |
| Alleen CJK                                      |    315.8 |
| Gemengde CJK                                    |    206.3 |
| Gemengde ANSI/UTF-8 (met vastgehouden snapshot) |    662.9 |

### Diffen en renderen

De eenheid in de tabel is `µs`; lager is beter.

| Bewerking                                         | Gemiddelde |
| ------------------------ | ----: |
| Diffcodering                                      |      19.67 |
| Diffcodering (schrijven naar hergebruikte buffer) |      19.90 |
| Diff-roundtrip                                    |      51.40 |
| Diffdecodering                                    |      30.39 |
| ANSI-rendering                                    |      27.46 |
| Diffcodering van één cel                          |      0.419 |
| ANSI-rendering van één cel                        |      0.427 |
| Diffcodering bij scrollen                         |      1.383 |
| ANSI-rendering bij scrollen                       |      1.202 |

### Voorspelling en statussynchronisatie

Voor voorspellingen is de eenheid in de tabel `ns`, voor de overige metingen `µs`.

| Benchmark                                                      | Gemiddelde |
| ---------------------- | ----: |
| Voorspelling van toetsaanslagen                                |       44.2 |
| SSP-diffcodering met woordenboek                               |      47.91 |
| Herassemblage van SSP-fragmenten in omgekeerde volgorde, 280 B |      88.01 |

### Benchmarkmethodiek

Voor het VT-parseren worden herhaaldelijk vooraf gegenereerde frames van 200×60 aangeboden, waarbij alleen ASCII, CJK, SGR en scrollen met schermvullende uitvoer aan bod komen; diffen en renderen worden afzonderlijk gemeten voor volledige schermen en wijzigingen van één cel; bij de voorspelling worden het in de wachtrij plaatsen van één toetsaanslag en de lokale echo gemeten; bij SSP-fragmentering worden de compressie van 40 frames en de herassemblage van 280 bytes in omgekeerde volgorde gemeten.

### Reproductie

```sh
cargo bench -p bbb-term --bench term_hotpath
```
