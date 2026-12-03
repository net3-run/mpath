A mérés időpontja: 2026-12-01; Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-elemzés

A táblázat mértékegysége `MiB/s`, a nagyobb érték a jobb; a bemenet minden esetben egy 200×60-as képernyő egy képkockája.

| Terhelés                                      | Átviteli sebesség |
| --------------------------- | -----: |
| Ismétlődő SGR                                 |            1039.1 |
| Tiszta ASCII                                  |             700.3 |
| Vegyes ANSI/UTF-8                             |             673.0 |
| Görgetéses képernyőfrissítés                  |             507.5 |
| Tiszta CJK                                    |             315.8 |
| Vegyes CJK                                    |             206.3 |
| Vegyes ANSI/UTF-8 (megtartott pillanatképpel) |             662.9 |

### Különbségkezelés és renderelés

A táblázat mértékegysége `µs`, a kisebb érték a jobb.

| Művelet                                              | Átlag |
| ------------------------ | ----: |
| Különbségkódolás                                     | 19.67 |
| Különbségkódolás (újrahasznosított pufferbe írással) | 19.90 |
| Különbség kódolási-dekódolási ciklusa                | 51.40 |
| Különbségdekódolás                                   | 30.39 |
| ANSI-renderelés                                      | 27.46 |
| Egyetlen cella különbségkódolása                     | 0.419 |
| Egyetlen cella ANSI-renderelése                      | 0.427 |
| Görgetés különbségkódolása                           | 1.383 |
| Görgetés ANSI-renderelése                            | 1.202 |

### Előrejelzés és állapotszinkronizálás

A táblázatban az előrejelzés mértékegysége `ns`, a többi mérésé `µs`.

| Mérési feladat                                             | Átlag |
| ---------------------- | ----: |
| Billentyűleütés előrejelzése                               |  44.2 |
| SSP szótáralapú különbségkódolása                          | 47.91 |
| SSP-szegmensek fordított sorrendű újraösszeállítása, 280 B | 88.01 |

### Mérési módszer

A VT-elemzés során előre generált 200×60-as képkockákat adagolunk ismételten, tiszta ASCII-, CJK-, SGR- és görgetéses képernyőfrissítési terhelésekkel; a különbségkezelést és a renderelést teljes képernyőn, illetve egyetlen cella felülírásakor külön mérjük; az előrejelzés egy billentyűleütés várólistára helyezését és helyi visszhangját méri; az SSP-szegmenseknél 40 képkocka tömörítését és 280 bájt fordított sorrendű újraösszeállítását mérjük.

### Reprodukálás

```sh
cargo bench -p bbb-term --bench term_hotpath
```
