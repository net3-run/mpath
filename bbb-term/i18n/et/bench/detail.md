Mõõtmisaeg: 2026-12-01; Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT parsimine

Tabeli ühik on `MiB/s`, mida suurem, seda parem; sisendiks on alati üks 200×60 ekraani kaader.

| Koormus                                   | Läbilaskevõime |
| --------------------------- | -----: |
| Korduv SGR                                |         1039.1 |
| Puhas ASCII                               |          700.3 |
| Segatud ANSI/UTF-8                        |          673.0 |
| Keriv ekraanivärskendus                   |          507.5 |
| Puhas CJK                                 |          315.8 |
| CJK segu                                  |          206.3 |
| Segatud ANSI/UTF-8 (hetktõmmise hoidmine) |          662.9 |

### Diff ja renderdamine

Tabeli ühik on `µs`, mida väiksem, seda parem.

| Toiming                                                    | Keskmine |
| ------------------------ | ----: |
| Diff-kodeerimine                                           |    19.67 |
| Diff-kodeerimine (kirjutamine taaskasutatavasse puhvrisse) |    19.90 |
| Diff edasi-tagasi                                          |    51.40 |
| Diff-dekodeerimine                                         |    30.39 |
| ANSI renderdamine                                          |    27.46 |
| Üksiku lahtri diff-kodeerimine                             |    0.419 |
| Üksiku lahtri ANSI renderdamine                            |    0.427 |
| Kerimise diff-kodeerimine                                  |    1.383 |
| Kerimise ANSI renderdamine                                 |    1.202 |

### Ennustus ja oleku sünkroonimine

Tabelis on ennustuse ühik `ns`, ülejäänud ühikud `µs`.

| Benchmark                                                      | Keskmine |
| ---------------------- | ----: |
| Klahvivajutuse ennustus                                        |     44.2 |
| SSP sõnastiku diff-kodeerimine                                 |    47.91 |
| SSP fragmentide vastupidises järjekorras ümberkoostamine 280 B |    88.01 |

### Mõõtmismetoodika

VT parsimisel antakse korduvalt ette eelgenereeritud 200×60 kaadrid, mis hõlmavad puhast ASCII-t, CJK-d, SGR-i ja kerivat ekraanivärskendust; diffi ja renderdamist mõõdetakse eraldi täisekraanil ja üksiku lahtri muutmisel; ennustuse puhul mõõdetakse ühe klahvivajutuse järjekorda lisamist ja kohalikku kaja; SSP fragmentide puhul mõõdetakse 40 kaadri pakkimist ja 280 baidi vastupidises järjekorras ümberkoostamist.

### Reprodutseerimine

```sh
cargo bench -p bbb-term --bench term_hotpath
```
