Am meastóireachta: 2026-12-01; Apple M2 Max (12 núcleas, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Cnuasú VT

Aonaid sa tábla: `MiB/s`; is fearr is mó; fráma amháin de scáileán 200×60 gach urlár.

| Oird                                        | Caiththreos |
| --------------------------- | -----: |
| Athrá SGR                                   |      1039.1 |
| ASCII glan                                  |       700.3 |
| Meascán ANSI/UTF-8                          |       673.0 |
| Scrollú an scáileáin                        |       507.5 |
| CJK glan                                    |       315.8 |
| CJK measc                                   |       206.3 |
| Meascán ANSI/UTF-8 (gnáthshnaiph á coimeád) |       662.9 |

### Difríochtaí agus Léiriú

Aonaid sa tábla: `µs`; is fearr is lú.

| Oibríocht                                       |  Meán |
| ------------------------ | ----: |
| Códiú difríochta                                | 19.67 |
| Códiú difríochta (scríobh i mbuafhar athúsáide) | 19.90 |
| Rith-ainm difríochta                            | 51.40 |
| Dhíchódiú difríochta                            | 30.39 |
| Léiriú ANSI                                     | 27.46 |
| Códiú difríochta cille amháin                   | 0.419 |
| Léiriú ANSI cille amháin                        | 0.427 |
| Códiú difríochta scrollaithe                    | 1.383 |
| Léiriú ANSI scrollaithe                         | 1.202 |

### Fhorálú agus Ghnéachtú Stáit

Aonaid don fhorálú sa tábla: `ns`; aonaid eile: `µs`.

| Bunphointe                                 |  Meán |
| ---------------------- | ----: |
| Forálú eochrach                            |  44.2 |
| Códiú difríochta dicten SSP                | 47.91 |
| Athchóiriú roinne SSP in ord uathach 280 B | 88.01 |

### Modh Torthuithe

Cnuasóidh VT frámaí 200×60 a rinneadh roimhe, ag slánú ASCII glan, CJK, SGR, agus scrollú an scáileáin; tomhaidh difríochtaí agus léiriú ar an scáileán iomlán agus ar athscríobh cille amháin ar leith; tomhaidh forálú cúna eochrach amháin agus taispeáint áitiúil; tomhaidh 40 fráma SSP comhbhrúite agus 280 bheidin athchóirithe in ord uathach.

### Athchóiriú

```sh
cargo bench -p bbb-term --bench term_hotpath
```
