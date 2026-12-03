Data della valutazione: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsing VT

Le unità nella tabella sono `MiB/s`; più è alto, meglio è. Gli input sono tutti un frame di uno schermo 200×60.

| Carico                                | Throughput |
| --------------------------- | -----: |
| SGR ripetuto                          |     1039.1 |
| ASCII puro                            |      700.3 |
| ANSI/UTF-8 misto                      |      673.0 |
| Scrolling intensivo                   |      507.5 |
| Solo CJK                              |      315.8 |
| CJK misto                             |      206.3 |
| ANSI/UTF-8 misto (snapshot mantenuto) |      662.9 |

### Diff e rendering

Le unità nella tabella sono `µs`; più è basso, meglio è.

| Operazione                                       | Media |
| ------------------------ | ----: |
| Codifica diff                                    | 19.67 |
| Codifica diff (scrittura su buffer riutilizzato) | 19.90 |
| Round-trip del diff                              | 51.40 |
| Decodifica diff                                  | 30.39 |
| Rendering ANSI                                   | 27.46 |
| Codifica diff per cella                          | 0.419 |
| Rendering ANSI per cella                         | 0.427 |
| Codifica diff di scorrimento                     | 1.383 |
| Rendering ANSI di scorrimento                    | 1.202 |

### Predizione e sincronizzazione dello stato

Nella tabella, le unità di predizione sono `ns`, le altre unità sono `µs`.

| Benchmark                                                  | Media |
| ---------------------- | ----: |
| Predizione dei tasti                                       |  44.2 |
| Codifica diff del dizionario SSP                           | 47.91 |
| Riassemblaggio in ordine inverso di frammenti SSP da 280 B | 88.01 |

### Metodologia di valutazione

Il parsing VT viene alimentato ripetutamente con frame 200×60 pre-generati, coprendo ASCII puro, CJK, SGR e scrolling intensivo; diff e rendering vengono misurati separatamente su schermo completo e su riscrittura di singola cella; la predizione misura l'accodamento di una pressione di tasto e l'eco locale; la frammentazione SSP misura la compressione di 40 frame e il riassemblaggio in ordine inverso di 280 byte.

### Riproduzione

```sh
cargo bench -p bbb-term --bench term_hotpath
```
