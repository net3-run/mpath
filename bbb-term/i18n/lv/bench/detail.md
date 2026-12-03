Novērtēšanas laiks: 2026-12-01; Apple M2 Max (12 kodoli, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT parsēšana

Mērvienība tabulā ir `MiB/s`, jo lielāka, jo labāka; ievade ir viens 200×60 ekrāna kadrs.

| Slodze                                   | Caurlaidspēja |
| --------------------------- | -----: |
| Atkārtots SGR                            |        1039.1 |
| Tīrs ASCII                               |         700.3 |
| Jaukts ANSI/UTF-8                        |         673.0 |
| Ritināšanas plūdi                        |         507.5 |
| Tīrs CJK                                 |         315.8 |
| CJK jaukts                               |         206.3 |
| Jaukts ANSI/UTF-8 (turot momentuzņēmumu) |         662.9 |

### Delta un renderēšana

Mērvienība tabulā ir `µs`, jo mazāka, jo labāka.

| Darbība                                                  | Vidēji |
| ------------------------ | ----: |
| Delta kodēšana                                           |  19.67 |
| Delta kodēšana (rakstīšana atkārtoti izmantotajā buferī) |  19.90 |
| Delta turp-atpakaļ                                       |  51.40 |
| Delta dekodēšana                                         |  30.39 |
| ANSI renderēšana                                         |  27.46 |
| Vienas šūnas delta kodēšana                              |  0.419 |
| Vienas šūnas ANSI renderēšana                            |  0.427 |
| Ritināšanas delta kodēšana                               |  1.383 |
| Ritināšanas ANSI renderēšana                             |  1.202 |

### Paredzēšana un stāvokļa sinhronizācija

Paredzēšanas mērvienība tabulā ir `ns`, pārējās mērvienības ir `µs`.

| Etalons                                                  | Vidēji |
| ---------------------- | ----: |
| Taustiņu paredzēšana                                     |   44.2 |
| SSP vārdnīcas delta kodēšana                             |  47.91 |
| SSP fragmentu atkārtota salikšana apgrieztā secībā 280 B |  88.01 |

### Novērtēšanas metode

VT parsēšanai atkārtoti tiek padoti iepriekš ģenerēti 200×60 kadri, aptverot tīru ASCII, CJK, SGR un ritināšanas plūdus; delta un renderēšana tiek mērīta attiecīgi pilna ekrāna un vienas šūnas pārrakstīšanas gadījumos; paredzēšana mēra viena taustiņa ievietošanu rindā un vietējo atbalsi; SSP fragmentu mērījums ietver 40 kadru saspiešanu un 280 baitu atkārtotu salikšanu apgrieztā secībā.

### Reproducēšana

```sh
cargo bench -p bbb-term --bench term_hotpath
```
