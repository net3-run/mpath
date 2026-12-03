Mérés ideje: 2026-12-01; Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Adatréteg-késleltetés

A táblázat egysége `ns`, minél kisebb, annál jobb; a 1k csomagos loopback csomagonkénti átlaga.

| Mérés                                                   |       Átlag |
| ------------------------ | ----------: |
| Adatkeret-fejlék kódolás/dekódolás                      |        60.8 |
| ACK keret kódolás/dekódolás                             |       104.0 |
| 1k csomagos loopback (csomagonként)                     |     1,067.6 |
| 1 MiB négyúti rendezetlen újrakomponálás                |   139,725.3 |
| 4 útvonal, 5% csomagveszteség, SACK-alapú helyreállítás | 1,610,945.6 |

### Adatréteg-átviteli teljesítmény

A táblázat egysége `GiB/s`, minél nagyobb, annál jobb.

| Mérés                                                   | Átviteli teljesítmény |
| ------------------------ | ----: |
| Adatkeret-fejlék kódolás/dekódolás                      |                 19.93 |
| 1 MiB négyúti rendezetlen újrakomponálás                |                  6.99 |
| 4 útvonal, 5% csomagveszteség, SACK-alapú helyreállítás |                  0.75 |

A 1k csomagos loopback 0,94 Mpps.

### Tesztelési módszer

Minden benchmark 3 másodperes önálló bemelegítéssel indul, majd 100 minta átlaga kerül kiszámításra. A fejlék- és ACK-kódolás/dekódolás 1300 bájtos hasznos adatot használ; a négyútvonalas helyreállítás 5% csomagveszteséget és 1,3 MB össztömeget rögzít; a rendezetlen újrakomponálás 1 MiB-os üzenetet használ, minden blokk rendezetlen sorrendben érkezik.

### reprodukció

```sh
cargo bench -p mpath-core --bench core_hotpath
```
