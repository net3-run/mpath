Data del benchmark: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latenza del piano dati

Unità nella tabella: `ns`, più basso è migliore; loopback di 1k pacchetti ammortizzato per pacchetto.

| Benchmark                                   |       Media |
| ------------------------ | ----------: |
| Codifica/decodifica intestazione frame dati |        60.8 |
| Codifica/decodifica frame ACK               |       104.0 |
| Loopback 1k pacchetti (per pacchetto)       |     1,067.6 |
| Ricostruzione out-of-order 4 vie, 1 MiB     |   139,725.3 |
| Recupero SACK, 4 percorsi, 5% di perdita    | 1,610,945.6 |

### Throughput del piano dati

Unità nella tabella: `GiB/s`, più alto è migliore.

| Benchmark                                   | Throughput |
| ------------------------ | ----: |
| Codifica/decodifica intestazione frame dati |      19.93 |
| Ricostruzione out-of-order 4 vie, 1 MiB     |       6.99 |
| Recupero SACK, 4 percorsi, 5% di perdita    |       0.75 |

Il loopback di 1k pacchetti è 0.94 Mpps.

### Metodo di benchmark

Ogni benchmark ha un warm-up indipendente di 3 secondi, seguiti dalla raccolta di 100 campioni per calcolare la media. La codifica/decodifica delle intestazioni dei frame e degli ACK utilizza un payload di 1300 byte; il recupero a 4 percorsi ha una perdita fissa del 5% e un volume totale di 1.3 MB; la ricostruzione out-of-order utilizza messaggi da 1 MiB con ogni blocco che arriva in ordine casuale.

### Riproduzione

```sh
cargo bench -p mpath-core --bench core_hotpath
```
