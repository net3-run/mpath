Testotempo: 2026-12-01; Apple M2 Max (12 kernoj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`。

### Analizado de VT

La unuo en la tabelo estas `MiB/s`, ju pli granda, des pli bona; ĉiuj enigoj estas po unu kadro de ekrano 200×60。

| Ŝarĝo                                         | Trairrapido |
| --------------------------- | -----: |
| Ripetata SGR                                  |      1039.1 |
| Pura ASCII                                    |       700.3 |
| Miksita ANSI/UTF-8                            |       673.0 |
| Intensa rulumado                              |       507.5 |
| Pura CJK                                      |       315.8 |
| Miksita CJK                                   |       206.3 |
| Miksita ANSI/UTF-8 (kun retenita momentkopio) |       662.9 |

### Diferencaĵoj kaj bildigo

La unuo en la tabelo estas `µs`, ju pli malgranda, des pli bona。

| Operacio                                         | Mezumo |
| ------------------------ | ----: |
| Diferencaĵa kodado                               |  19.67 |
| Diferencaĵa kodado (kun skribo al reuzata bufro) |  19.90 |
| Diferencaĵa tien-reen-vojo                       |  51.40 |
| Diferencaĵa malkodado                            |  30.39 |
| ANSI-bildigo                                     |  27.46 |
| Unuĉela diferencaĵa kodado                       |  0.419 |
| Unuĉela ANSI-bildigo                             |  0.427 |
| Ruluma diferencaĵa kodado                        |  1.383 |
| Ruluma ANSI-bildigo                              |  1.202 |

### Prognozo kaj sinkronigo de stato

En la tabelo, la unuo de prognozo estas `ns`, kaj la unuo de la ceteraj estas `µs`。

| Testo                                             | Mezumo |
| ---------------------- | ----: |
| Prognozo de klavpremo                             |   44.2 |
| Diferencaĵa kodado per SSP-vortaro                |  47.91 |
| Rekunigo de SSP-fragmentoj en inversa ordo, 280 B |  88.01 |

### Testmetodo

Al la VT-analizado oni ripete enigas antaŭe generitajn kadrojn 200×60, kovrante puran ASCII, CJK, SGR kaj intensan rulumadon; diferencaĵoj kaj bildigo estas mezurataj aparte ĉe plena ekrano kaj unuĉela modifo; la prognozo mezuras enmeton de unu klavpremo en atendovicon kaj lokan eĥon; pri SSP-fragmentoj oni mezuras la kunpremadon de 40 kadroj kaj la rekunigon de 280 bajtoj en inversa ordo。

### Reproduktado

```sh
cargo bench -p bbb-term --bench term_hotpath
```
