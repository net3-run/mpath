Arviointiaika: 2026-12-01; Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-jäsennys

Taulukossa yksikkö on `MiB/s`, mitä suurempi, sitä parempi; kaikki syötteet ovat 200×60-näytön kehyksiä.

| Kuormitus                                     | Läpäisy |
| --------------------------- | -----: |
| SGR:n toisto                                  |  1039.1 |
| Pelkkä ASCII                                  |   700.3 |
| Sekoitettu ANSI/UTF-8                         |   673.0 |
| Vierivä ruuduntäyttö                          |   507.5 |
| Pelkkä CJK                                    |   315.8 |
| CJK-sekoitus                                  |   206.3 |
| Sekoitettu ANSI/UTF-8 (tilannekuvaa pidetään) |   662.9 |

### Diff ja renderöinti

Taulukossa yksikkö on `µs`, mitä pienempi, sitä parempi.

| Operaatio                                         | Keskiarvo |
| ------------------------ | ----: |
| Diff-koodaus                                      |     19.67 |
| Diff-koodaus (kirjoitus uudelleenkäyttöpuskuriin) |     19.90 |
| Diff-edestakainen kierros                         |     51.40 |
| Diff-dekoodaus                                    |     30.39 |
| ANSI-renderöinti                                  |     27.46 |
| Yhden solun diff-koodaus                          |     0.419 |
| Yhden solun ANSI-renderöinti                      |     0.427 |
| Vierityksen diff-koodaus                          |     1.383 |
| Vierityksen ANSI-renderöinti                      |     1.202 |

### Ennakointi ja tilan synkronointi

Taulukossa ennakoinnin yksikkö on `ns`, muut yksiköt ovat `µs`.

| Benchmark                                              | Keskiarvo |
| ---------------------- | ----: |
| Painalluksen ennakointi                                |      44.2 |
| SSP-sanakirjan diff-koodaus                            |     47.91 |
| SSP-fragmenttien käänteinen uudelleenkoostaminen 280 B |     88.01 |

### Arviointimenetelmä

VT-jäsennykseen syötetään toistuvasti ennalta luotuja 200×60-kehyksiä, kattaen pelkän ASCII:n, CJK:n, SGR:n ja vierivän ruuduntäytön; diff ja renderöinti mitataan erikseen koko näytön ja yhden solun muutoksilla; ennakointi mittaa yhden näppäinpainalluksen jonoon lisäämisen ja paikallisen kaiun; SSP-fragmentointi mittaa 40 kehyksen pakkaamisen ja 280 tavun käänteisen uudelleenkoostamisen.

### Toistaminen

```sh
cargo bench -p bbb-term --bench term_hotpath
```
