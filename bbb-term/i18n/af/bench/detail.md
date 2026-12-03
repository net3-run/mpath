Toetstyd: 2026-12-01; Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT-ontleed

Eenhede in die tabel `MiB/s`, hoe groter hoe beter; invoer is almal een raam van 'n 200×60 skerm.

| Belasting                              | Deurset |
| --------------------------- | -----: |
| Herhalende SGR                         |  1039.1 |
| Puur ASCII                             |   700.3 |
| Gemengde ANSI/UTF-8                    |   673.0 |
| Rol-opdatering                         |   507.5 |
| Puur CJK                               |   315.8 |
| CJK gemeng                             |   206.3 |
| Gemengde ANSI/UTF-8 (met momentopname) |   662.9 |

### Verskille en weergawe

Eenhede in die tabel `µs`, hoe kleiner hoe beter.

| Bediening                                       | Gemiddeld |
| ------------------------ | ----: |
| Verskil-kodering                                |     19.67 |
| Verskil-kodering (skryf na hergebruikte buffer) |     19.90 |
| Verskil-rystour                                 |     51.40 |
| Verskil-dekodering                              |     30.39 |
| ANSI-weergawe                                   |     27.46 |
| Enkelesel-verskil-kodering                      |     0.419 |
| Enkelesel-ANSI-weergawe                         |     0.427 |
| Rol-verskil-kodering                            |     1.383 |
| Rol-ANSI-weergawe                               |     1.202 |

### Voorspelling en status-sinkronisasie

Voorspellings-eenhede in die tabel `ns`, ander eenhede `µs`.

| Verwysing                              | Gemiddeld |
| ---------------------- | ----: |
| Sleutel-voorspelling                   |      44.2 |
| SSP-leksikon-verskil-kodering          |     47.91 |
| SSP-fragment omgekeerde heropbou 280 B |     88.01 |

### Toetstegniek

VT-ontleed herhaal die voeding van vooraf gegenereerde 200×60-rame, dekkend puur ASCII, CJK, SGR en rol-opdatering; verskille en weergawe word onderskeidelik gemeet op 'n volledige skerm en enkelesel-skrywings; voorspelling meet een sleutelinvoering in die waglyn en plaaslike terugweerslag; SSP-fragmente meet 40-rame-kompressie en 280-byte omgekeerde heropbou.

### Reproduksie

```sh
cargo bench -p bbb-term --bench term_hotpath
```
