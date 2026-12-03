Evalueringsdato: 2026-12-01; Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Dataflade-latens

Enheden i tabellen er `ns` — jo lavere, jo bedre; 1k pakker i loopback beregnet pr. pakke.

| Benchmark                                   |  Gennemsnit |
| ------------------------ | ----------: |
| Dataframe-header kode/decode                |        60.8 |
| ACK-frame kode/decode                       |       104.0 |
| 1k pakker i loopback (pr. pakke)            |     1,067.6 |
| 1 MiB fire-vejs out-of-order reassemblering |   139,725.3 |
| 4 stier 5% pakketab SACK-recovery           | 1,610,945.6 |

### Dataflade-gennemstrømning

Enheden i tabellen er `GiB/s` — jo højere, jo bedre.

| Benchmark                                   | Gennemstrømning |
| ------------------------ | ----: |
| Dataframe-header kode/decode                |           19.93 |
| 1 MiB fire-vejs out-of-order reassemblering |            6.99 |
| 4 stier 5% pakketab SACK-recovery           |            0.75 |

1k pakker i loopback svarer til 0.94 Mpps.

### Evalueringsmetode

Hver benchmark varmes uafhængigt op i 3 sek., hvorefter 100 samples indsamles og gennemsnittet beregnes. Frame-header og ACK kode/decode bruger 1300 bytes payload; 4-stiers gendannelse bruger fastsat 5% pakketab og i alt 1.3 MB; out-of-order reassemblering bruger en 1 MiB-meddelelse, hvor hver blok ankommer i uretmæssig rækkefølge.

### Reproduktion

```sh
cargo bench -p mpath-core --bench core_hotpath
```
