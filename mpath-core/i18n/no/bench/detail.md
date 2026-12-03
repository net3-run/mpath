Testdato: 2026-12-01; Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latens i dataplanet

Enheter i tabellen: `ns`, lavere er bedre; 1k-pakkeloopback fordelt per pakke.

| Test                                           | Gjennomsnitt |
| ------------------------ | ----------: |
| Koding/avkoding av data-rammehoder             |         60.8 |
| Koding/avkoding av ACK-rammer                  |        104.0 |
| 1k-pakkeloopback inngang/utgang (per pakke)    |      1,067.6 |
| 1 MiB fire kanaler, reassembler (out-of-order) |    139,725.3 |
| 4 stier, 5 % pakketap, SACK-gjenoppretting     |  1,610,945.6 |

### Gjennomstrømning i dataplanet

Enheter i tabellen: `GiB/s`, høyere er bedre.

| Test                                           | Gjennomstrømning |
| ------------------------ | ----: |
| Koding/avkoding av data-rammehoder             |            19.93 |
| 1 MiB fire kanaler, reassembler (out-of-order) |             6.99 |
| 4 stier, 5 % pakketap, SACK-gjenoppretting     |             0.75 |

1k-pakkeloopback er 0,94 Mpps.

### Testmetode

Hver test forvarmes uavhengig i 3 sekunder, deretter samles 100 prøver for å finne gjennomsnittet. Koding/avkoding av rammehoder og ACK bruker 1300 bytes last; fire-sti-gjenoppretting bruker fast 5 % pakketap og 1,3 MB totalt; out-of-order-reassembler bruker en 1 MiB-melding, og hver blokk ankommer i tilfeldig rekkefølge.

### Reproduksjon

```sh
cargo bench -p mpath-core --bench core_hotpath
```
