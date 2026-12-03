Mätdatum: 2026-12-01; Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-parsning

Enheterna i tabellen är `MiB/s`; ju högre, desto bättre; ingångarna är alla en bildruta från en 200×60-skärm.

| Arbetsbelastning                  | Genomströmning |
| --------------------------- | -----: |
| Upprepad SGR                      |         1039.1 |
| Ren ASCII                         |          700.3 |
| Blandad ANSI/UTF-8                |          673.0 |
| Rullande skärmflöde               |          507.5 |
| Ren CJK                           |          315.8 |
| Blandad CJK                       |          206.3 |
| Blandad ANSI/UTF-8 (med snapshot) |          662.9 |

### Diff och rendering

Enheterna i tabellen är `µs`; ju lägre, desto bättre.

| Åtgärd                                           | Medelvärde |
| ------------------------ | ----: |
| Diff-kodning                                     |      19.67 |
| Diff-kodning (skrivning till återanvänd buffert) |      19.90 |
| Diff-rundtur                                     |      51.40 |
| Diff-avkodning                                   |      30.39 |
| ANSI-rendering                                   |      27.46 |
| Diff-kodning per cell                            |      0.419 |
| ANSI-rendering per cell                          |      0.427 |
| Rullande diff-kodning                            |      1.383 |
| Rullande ANSI-rendering                          |      1.202 |

### Prediktion och tillståndssynkronisering

Prediktionsenheten i tabellen är `ns`, övriga enheter är `µs`.

| Benchmark                                          | Medelvärde |
| ---------------------- | ----: |
| Tangenttrycksprediktion                            |       44.2 |
| SSP-ordboksdiff-kodning                            |      47.91 |
| SSP-fragment, återmontering i omvänd ordning 280 B |      88.01 |

### Utvärderingsmetod

VT-parsning matar upprepade gånger in förgenererade 200×60-bildrutor och omfattar ren ASCII, CJK, SGR samt rullande skärmflöde; diff och rendering mäts separat för fullskärmsuppdateringar respektive uppdateringar av enstaka celler; prediktion mäter inköning av ett tangenttryck och lokalt eko; SSP-fragment mäter komprimering av 40 bildrutor och återmontering av 280 byte i omvänd ordning.

### Reproduktion

```sh
cargo bench -p bbb-term --bench term_hotpath
```
