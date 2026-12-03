Utvärderingstid: 2026-12-01; Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latens i dataplanet

Enheter i tabellen är `ns`; lägre värde är bättre. 1k-paketers loopback rapporteras som medelvärde per paket.

| Benchmark                                       |  Medelvärde |
| ------------------------ | ----------: |
| Kodning/avkodning av dataramhuvud               |        60.8 |
| Kodning/avkodning av ACK-ram                    |       104.0 |
| 1k-paketers loopback sänd/mottag (per paket)    |     1,067.6 |
| Oordnad återsamling, fyrvägs, 1 MiB             |   139,725.3 |
| SACK-återhämtning, fyra vägar, 5 % paketförlust | 1,610,945.6 |

### Genomputs i dataplanet

Enheter i tabellen är `GiB/s`; högre värde är bättre.

| Benchmark                                       | Genomputs |
| ------------------------ | ----: |
| Kodning/avkodning av dataramhuvud               |     19.93 |
| Oordnad återsamling, fyrvägs, 1 MiB             |      6.99 |
| SACK-återhämtning, fyra vägar, 5 % paketförlust |      0.75 |

1k-paketers loopback ger 0,94 Mpps.

### Utvärderingsmetod

Varje benchmark förvärms oberoende i 3 sekunder, varefter 100 prover samlas och medelvärdet beräknas. Kodning/avkodning av ramhuvud och ACK använder en last på 1 300 byte; fyrvägsåterhämtning använder fast 5 % paketförlust och 1,3 MB totalvolym; oordnad återsamling använder 1 MiB-meddelanden där varje block ankommer i oordnad sekvens.

### Reproduktion

```sh
cargo bench -p mpath-core --bench core_hotpath
```
