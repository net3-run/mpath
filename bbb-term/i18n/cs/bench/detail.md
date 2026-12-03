Doba měření: 2026-12-01; Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Analýza VT

Jednotky v tabulce: `MiB/s`, vyšší je lépe; vstupy jsou vždy jeden snímek obrazovky 200×60.

| Zátěž                                   | Propustnost |
| --------------------------- | -----: |
| Opakování SGR                           |      1039.1 |
| Čistý ASCII                             |       700.3 |
| Smíšené ANSI/UTF-8                      |       673.0 |
| Kulový posuv obrazovky                  |       507.5 |
| Čistý CJK                               |       315.8 |
| Smíšený CJK                             |       206.3 |
| Smíšené ANSI/UTF-8 (s podržením snímků) |       662.9 |

### Rozdíl a vykreslení

Jednotky v tabulce: `µs`, nižší je lépe.

| Operace                                            | Průměr |
| ------------------------ | ----: |
| Kodování rozdílu                                   |  19.67 |
| Kodování rozdílu (zapis do opakovatelného bufferu) |  19.90 |
| Zpětný cyklus rozdílu                              |  51.40 |
| Dekódování rozdílu                                 |  30.39 |
| Vykreslení ANSI                                    |  27.46 |
| Kodování rozdílu jednotlivé buňky                  |  0.419 |
| Vykreslení ANSI jednotlivé buňky                   |  0.427 |
| Kodování rozdílu posuvu                            |  1.383 |
| Vykreslení ANSI posuvu                             |  1.202 |

### Předpovídání a synchronizace stavu

Předpovědi v tabulce jsou v `ns`, ostatní jednotky v `µs`.

| Základ                                         | Průměr |
| ---------------------- | ----: |
| Předpověď stisknutí klávesy                    |   44.2 |
| Kodování rozdílu SSP slovníkem                 |  47.91 |
| SSP sestavení fragmentů v opačném pořadí 280 B |  88.01 |

### Metoda měření

Analýza VT: opakované podávání předem generovaných snímků 200×60, pokrývající čistý ASCII, CJK, SGR i kulový posuv obrazovky; rozdíly a vykreslení jsou měřeny zvlášť pro celou obrazovku i pro úpravu jednotlivé buňky; předpověď měří jedno zařazení klávesy a lokální echo; SSP fragmenty měří kompresi 40 snímků a sestavení 280 bajtů v opačném pořadí.

### Reprodukce

```sh
cargo bench -p bbb-term --bench term_hotpath
```
