Toetse tyd：2026-12-01；Apple M2 Max（12 kerne，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### Datavlak-latensie

Eenheid in tabel `ns`, hoe laer, hoe beter; 1k pakkette loopback, per pakkie gemiddeld.

| Benchmark                                |   Gemiddeld |
| ------------------------ | ----------: |
| Dataramete-kodeer/onthifseer             |        60.8 |
| ACK-ramete-kodeer/onthifseer             |       104.0 |
| 1k pakkette loopback aan/af (per pakkie) |     1,067.6 |
| 1 MiB vierweg-oor-ord heropbou           |   139,725.3 |
| 4 paaie 5% pakketsval SACK-hersing       | 1,610,945.6 |

### Datavlak-deurputs

Eenheid in tabel `GiB/s`, hoe hoër, hoe beter.

| Benchmark                          | Deurputs |
| ------------------------ | ----: |
| Dataramete-kodeer/onthifseer       |    19.93 |
| 1 MiB vierweg-oor-ord heropbou     |     6.99 |
| 4 paaie 5% pakketsval SACK-hersing |     0.75 |

1k pakkette loopback is 0.94 Mpps.

### Toetseprosedure

Elke benchmark word onafhanklik 3 sekondes voorverhit, waarna 100 monsters versamel word om die gemiddelde te bepaal. Ramete- en ACK-kodeer/onthifseer gebruik 'n 1300-bai-belasting; vierpaaie-hersing gebruik 'n vaste 5% pakketsval en 1.3 MB totale volume; oor-ord heropbou gebruik 1 MiB boodskappe, met elke blok oor-ord aankomend.

### Herhaal

```sh
cargo bench -p mpath-core --bench core_hotpath
```
