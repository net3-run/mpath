Amser meincnodi: 2026-12-01; Apple M2 Max (12 craidd, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Dosrannu VT

Unedau yn y tabl yw `MiB/s`, y mwyaf yw'r gorau; mae pob mewnbwn yn un ffrâm o sgrin 200×60.

| Llwyth                            | Trwybwn |
| --------------------------- | -----: |
| Ailadrodd SGR                     |  1039.1 |
| ASCII pur                         |   700.3 |
| ANSI/UTF-8 cymysg                 |   673.0 |
| Ailbeintio sgrolio                |   507.5 |
| CJK pur                           |   315.8 |
| CJK cymysg                        |   206.3 |
| ANSI/UTF-8 cymysg (yn dal ciplun) |   662.9 |

### Diff a rendro

Unedau yn y tabl yw `µs`, y lleiaf yw'r gorau.

| Gweithrediad                                       | Cymedr |
| ------------------------ | ----: |
| Amgodio diff                                       |  19.67 |
| Amgodio diff (ysgrifennu i fwffer a ailddefnyddir) |  19.90 |
| Taith gron diff                                    |  51.40 |
| Datgodio diff                                      |  30.39 |
| Rendro ANSI                                        |  27.46 |
| Amgodio diff un gell                               |  0.419 |
| Rendro ANSI un gell                                |  0.427 |
| Amgodio diff sgrolio                               |  1.383 |
| Rendro ANSI sgrolio                                |  1.202 |

### Rhagfynegi a chydamseru cyflwr

Uned rhagfynegi yn y tabl yw `ns`; y unedau eraill yw `µs`.

| Meincnod                                       | Cymedr |
| ---------------------- | ----: |
| Rhagfynegi allwedd                             |   44.2 |
| Amgodio diff geiriadur SSP                     |  47.91 |
| Ailgydosod darnau SSP 280 B yn y drefn wrthdro |  88.01 |

### Dull mesur

Mae dosrannu VT yn cael ei fwydo â fframiau 200×60 a gynhyrchwyd ymlaen llaw, dro ar ôl tro, sy'n cwmpasu ASCII pur, CJK, SGR ac ailbeintio sgrolio; mesurir diff a rendro ar sgrin gyflawn ac ar ailysgrifennu un gell ar wahân; mae'r rhagfynegiad yn mesur ciwio un wasgiad allwedd a'r adlais lleol; mae darn SSP yn mesur cywasgu 40 ffrâm ac ailgydosod 280 beit yn y drefn wrthdro.

### Atgynhyrchu

```sh
cargo bench -p bbb-term --bench term_hotpath
```
