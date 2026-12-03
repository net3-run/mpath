Dáta hodnotenia: 2026-12-01; Apple M2 Max (12-jadrový, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latencia dátovej roviny

Jednotky v tabuľke: `ns`, menšia hodnota je lepšia; 1k paketový loopback – priemer na jeden paket.

| Referenčný test                                                  |     Priemer |
| ------------------------ | ----------: |
| Enkódovanie a dekódovanie hlavičky dátového rámu                 |        60,8 |
| Enkódovanie a dekódovanie rámu ACK                               |       104,0 |
| 1k paketový loopback – odosielanie a prijímanie (na jeden paket) |     1 067,6 |
| Reasembláž 1 MiB, 4 cesty, porušené poradie                      |   139 725,3 |
| Obnova SACK, 4 cesty, 5 % strata paketov                         | 1 610 945,6 |

### Výkon dátovej roviny

Jednotky v tabuľke: `GiB/s`, vyššia hodnota je lepšia.

| Referenčný test                                  | Výkon |
| ------------------------ | ----: |
| Enkódovanie a dekódovanie hlavičky dátového rámu | 19,93 |
| Reasembláž 1 MiB, 4 cesty, porušené poradie      |  6,99 |
| Obnova SACK, 4 cesty, 5 % strata paketov         |  0,75 |

1k paketový loopback dosahuje 0,94 Mpps.

### Metóda hodnotenia

Každý referenčný test sa nezávisle zahreje po dobu 3 sekúnd, potom sa zberie 100 vzoriek a vypočíta sa ich priemer. Enkódovanie a dekódovanie hlavičky dátového rámu aj rámu ACK používa záťaž 1300 bajtov; obnova na 4 cestách má pevnú stratu 5 % paketov a celkový objem 1,3 MB; reasembláž v porušenom poradí používa správu 1 MiB, kde každý blok prichádza v porušenom poradí.

### Reprodukovateľnosť

```sh
cargo bench -p mpath-core --bench core_hotpath
```
