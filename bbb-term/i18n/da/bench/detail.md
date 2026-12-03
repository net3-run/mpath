Evalueringsdato: 2026-12-01; Apple M2 Max (12 ker, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-parsing

Enheder i tabellen: `MiB/s`, jo højere desto bedre; input er alle én ram fra en 200×60-skærm.

| Belastning                                  | Gennemstrømning |
| --------------------------- | -----: |
| Gentagende SGR                              |          1039.1 |
| Ren ASCII                                   |           700.3 |
| Blandet ANSI/UTF-8                          |           673.0 |
| Scrollende opdatering                       |           507.5 |
| Ren CJK                                     |           315.8 |
| CJK-blandet                                 |           206.3 |
| Blandet ANSI/UTF-8 (med fastholdt snapshot) |           662.9 |

### Differencer og rendering

Enheder i tabellen: `µs`, jo lavere desto bedre.

| Operation                                         | Gennemsnit |
| ------------------------ | ----: |
| Differente-encoding                               |      19.67 |
| Differente-encoding (skriv til genanvendt puffer) |      19.90 |
| Differente-rundtur                                |      51.40 |
| Differente-dekoding                               |      30.39 |
| ANSI-rendering                                    |      27.46 |
| Enkeltcelle-differente-encoding                   |      0.419 |
| Enkeltcelle-ANSI-rendering                        |      0.427 |
| Scroll-differente-encoding                        |      1.383 |
| Scroll-ANSI-rendering                             |      1.202 |

### Forudsigelse og tilstandssynkronisering

Forudsigelse i tabellen måles i `ns`, øvrige enheder i `µs`.

| Baseline                                | Gennemsnit |
| ---------------------- | ----: |
| Tastetryksforudsigelse                  |       44.2 |
| SSP-ordskravsdifferente-encoding        |      47.91 |
| SSP-fragment: invers genopbygning 280 B |      88.01 |

### Evalueringsmetode

VT-parsing udføres ved gentagen indmatning af forudgenererede 200×60-rammer og dækker ren ASCII, CJK, SGR og scrollende opdatering; differencer og rendering måles separat på fuld skærm og enkeltcelle-omskrivning; forudsigelse måler indelejning i køen for et tastetryk samt lokal genoplysning; SSP-fragment måler komprimering af 40 rammer og invers genopbygning af 280 byte.

### Reproduktion

```sh
cargo bench -p bbb-term --bench term_hotpath
```
