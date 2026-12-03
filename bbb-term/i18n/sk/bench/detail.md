Čas hodnotenia: 2026-12-01; Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsovanie VT

Jednotkou v tabuľke je `MiB/s`, vyššia hodnota je lepšia; všetky vstupy predstavujú jeden snímok obrazovky 200×60.

| Záťaž                                         | Priepustnosť |
| --------------------------- | -----: |
| Opakované SGR                                 |       1039.1 |
| Čisté ASCII                                   |        700.3 |
| Kombinované ANSI/UTF-8                        |        673.0 |
| Rolovanie obrazovky                           |        507.5 |
| Čisté CJK                                     |        315.8 |
| Kombinované CJK                               |        206.3 |
| Kombinované ANSI/UTF-8 (s ponechanou snímkou) |        662.9 |

### Rozdiely a vykresľovanie

Jednotkou v tabuľke je `µs`, nižšia hodnota je lepšia.

| Operácia                                                                | Priemer |
| ------------------------ | ----: |
| Kódovanie rozdielov                                                     |   19.67 |
| Kódovanie rozdielov (zápis do opakovane používanej vyrovnávacej pamäte) |   19.90 |
| Kódovanie a dekódovanie rozdielov                                       |   51.40 |
| Dekódovanie rozdielov                                                   |   30.39 |
| Vykresľovanie ANSI                                                      |   27.46 |
| Kódovanie rozdielov jednej bunky                                        |   0.419 |
| Vykresľovanie ANSI jednej bunky                                         |   0.427 |
| Kódovanie rozdielov pri rolovaní                                        |   1.383 |
| Vykresľovanie ANSI pri rolovaní                                         |   1.202 |

### Predikcia a synchronizácia stavu

Jednotkou predikcií v tabuľke je `ns`, jednotkou ostatných hodnôt je `µs`.

| Benchmark                                         | Priemer |
| ---------------------- | ----: |
| Predikcia stlačení klávesov                       |    44.2 |
| Kódovanie rozdielov slovníka SSP                  |   47.91 |
| Zostavenie fragmentov SSP v opačnom poradí, 280 B |   88.01 |

### Metodika hodnotenia

Pri parsovaní VT sa opakovane dodávali vopred vygenerované snímky 200×60 pokrývajúce čisté ASCII, CJK, SGR a rolovanie obrazovky; rozdiely a vykresľovanie sa merali osobitne na celej obrazovke a pri prepísaní jednej bunky; predikcia merala zaradenie jedného stlačenia klávesu do frontu a jeho lokálne zobrazenie; pri fragmentoch SSP sa merala kompresia 40 snímkov a zostavenie 280 bajtov v opačnom poradí.

### Reprodukcia

```sh
cargo bench -p bbb-term --bench term_hotpath
```
