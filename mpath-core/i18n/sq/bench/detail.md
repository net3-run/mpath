Koha e vlerësimit: 2026-12-01; Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Latenca e planit të të dhënave

Njësia në tabelë është `ns`, sa më e vogël, aq më mirë; loopback-i me 1k paketa llogaritet si mesatare për paketë.

| Testi                                                         |   Mesatarja |
| ------------------------ | ----------: |
| Kodimi/dekodimi i kokës së kuadrit të të dhënave              |        60.8 |
| Kodimi/dekodimi i kuadrit ACK                                 |       104.0 |
| Dërgimi dhe marrja në loopback me 1k paketa (për paketë)      |     1,067.6 |
| Rikomponimi i 1 MiB në katër rrugë me mbërritje jashtë rendit |   139,725.3 |
| Rikuperimi SACK me 5% humbje paketash në 4 rrugë              | 1,610,945.6 |

### Përçueshmëria e planit të të dhënave

Njësia në tabelë është `GiB/s`, sa më e madhe, aq më mirë.

| Testi                                                         | Përçueshmëria |
| ------------------------ | ----: |
| Kodimi/dekodimi i kokës së kuadrit të të dhënave              |         19.93 |
| Rikomponimi i 1 MiB në katër rrugë me mbërritje jashtë rendit |          6.99 |
| Rikuperimi SACK me 5% humbje paketash në 4 rrugë              |          0.75 |

Loopback-i me 1k paketa arrin 0.94 Mpps.

### Metoda e vlerësimit

Çdo test parapngohet veçmas për 3 sekonda, më pas mblidhen 100 mostra dhe merret mesatarja. Për kodimin/dekodimin e kokës së kuadrit dhe të kuadrit ACK përdoret një ngarkesë prej 1300 bajt; për rikuperimin në katër rrugë fiksohen humbja e paketave në 5% dhe vëllimi total në 1.3 MB; rikomponimi jashtë rendit përdor mesazhe prej 1 MiB, ku çdo bllok arrin jashtë rendit.

### Riprodhimi

```sh
cargo bench -p mpath-core --bench core_hotpath
```
