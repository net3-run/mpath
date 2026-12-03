Testdatum: 2026-12-01; Apple M2 Max (12-kern, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Vertraging van het dataplaan

Eenheid in de tabel: `ns`, kleiner is beter; loopback met 1k pakketten, gemiddeld per pakket.

| Benchmark                                                |  Gemiddelde |
| ------------------------ | ----------: |
| Dataframerkop coderen/decoderen                          |        60.8 |
| ACK-frame coderen/decoderen                              |       104.0 |
| 1k-pakket loopback verzenden/ontvangen (per pakket)      |     1,067.6 |
| 1 MiB herassemblage over 4 paden (willekeurige volgorde) |   139,725.3 |
| 4 paden, 5% pakketverlies, SACK-herstel                  | 1,610,945.6 |

### Doorvoer van het dataplaan

Eenheid in de tabel: `GiB/s`, groter is beter.

| Benchmark                                                | Doorvoer |
| ------------------------ | ----: |
| Dataframerkop coderen/decoderen                          |    19.93 |
| 1 MiB herassemblage over 4 paden (willekeurige volgorde) |     6.99 |
| 4 paden, 5% pakketverlies, SACK-herstel                  |     0.75 |

De loopback met 1k pakketten bedraagt 0.94 Mpps.

### Testmethode

Elke benchmark wordt onafhankelijk 3 seconden ingelopen, waarna 100 monsters worden verzameld om het gemiddelde te berekenen. Het coderen/decoderen van framerkoppen en ACK-frames gebruikt een belasting van 1300 bytes; bij herstel over 4 paden zijn 5% pakketverlies en een totaal van 1.3 MB vastgelegd; voor herassemblage wordt een bericht van 1 MiB gebruikt waarbij elk blok in willekeurige volgorde arriveert.

### Reproductie

```sh
cargo bench -p mpath-core --bench core_hotpath
```
