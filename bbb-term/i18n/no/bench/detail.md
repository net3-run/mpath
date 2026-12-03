Evalueringstidspunkt: 2026-12-01; Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-parsing

Enheten i tabellen er `MiB/s`; høyere er bedre. Alle inndata er én ramme fra en 200×60-skjerm.

| Belastning                                      | Gjennomstrømming |
| --------------------------- | -----: |
| Gjentatt SGR                                    |           1039.1 |
| Ren ASCII                                       |            700.3 |
| Blandet ANSI/UTF-8                              |            673.0 |
| Rulling av hele skjermen                        |            507.5 |
| Ren CJK                                         |            315.8 |
| Blandet CJK                                     |            206.3 |
| Blandet ANSI/UTF-8 (med beholdt øyeblikksbilde) |            662.9 |

### Diffing og rendering

Enheten i tabellen er `µs`; lavere er bedre.

| Operasjon                                  | Gjennomsnitt |
| ------------------------ | ----: |
| Diffkoding                                 |        19.67 |
| Diffkoding (skriving til gjenbrukt buffer) |        19.90 |
| Rundtur for diff                           |        51.40 |
| Diffdekoding                               |        30.39 |
| ANSI-rendering                             |        27.46 |
| Diffkoding for én celle                    |        0.419 |
| ANSI-rendering for én celle                |        0.427 |
| Diffkoding ved rulling                     |        1.383 |
| ANSI-rendering ved rulling                 |        1.202 |

### Prediksjon og tilstandssynkronisering

Enheten for prediksjon i tabellen er `ns`; de øvrige er `µs`.

| Referansetest                                                | Gjennomsnitt |
| ---------------------- | ----: |
| Tastetrykksprediksjon                                        |         44.2 |
| SSP-diffkoding med ordbok                                    |        47.91 |
| Reassemblering av SSP-fragmenter i omvendt rekkefølge, 280 B |        88.01 |

### Evalueringsmetode

VT-parsing ble målt ved gjentatt mating av forhåndsgenererte 200×60-rammer, med ren ASCII, CJK, SGR og rulling av hele skjermen; diffing og rendering ble målt separat for hele skjermen og endringer i én celle; prediksjon målte innlegging av ett tastetrykk i kø og lokalt ekko; SSP-fragmenter målte komprimering av 40 rammer og reassemblering av 280 byte i omvendt rekkefølge.

### Reproduksjon

```sh
cargo bench -p bbb-term --bench term_hotpath
```
