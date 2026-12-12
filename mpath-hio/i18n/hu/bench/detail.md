### Helyi végpontok közötti összehasonlítás

Értékelési környezet: Apple M2 Max (12 mag, 64 GiB), macOS aarch64; paritás `0x325c8c49406cb3d4`.

#### Folyamszállítás

A táblázat egysége `MiB/s`; minél nagyobb az érték, annál jobb. A relatív szorzó az aktuális implementáció és a megfelelő referenciaimplementáció hányadosa:

| Implementáció  | stream | relatív mpath | relatív tcp | relatív quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Kétirányú késleltetés

A táblázat egysége `µs`; minél kisebb az érték, annál jobb:

| Implementáció  | P50 | P95 | relatív mpath P50 | relatív mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Újratermelési parancs:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Eredeti adatok: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Belső forró útvonalak

Értékelés időpontja: 2026-12-01; Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nullakópiás műveletek és oldal-pool

A táblázat késleltetési egysége `ns`, szállítási egysége `GiB/s`.

| Útvonal                    |   Késleltetés |  Szállítás |
| ----------------------- | -----: | ----: |
| Megosztott GRO nullakópiás művelet, 44 szegmens    |  187.2 | 302.0 |
| GRO másolással, 44 szegmens          | 1590.4 |  35.6 |
| Oldal-pool seal/open, 1380 B   |  183.6 |   7.0 |
| Heap-másolás seal/open, 1380 B |  179.3 |   7.2 |

A GRO szállítási teljesítményét a szeletelt vagy másolt bájtok száma alapján számítjuk, a későbbi protokollkezelés nélkül; az oldal-pool és a heap útvonala egy-egy teljes seal/open műveletet tartalmaz.

#### Időzített körök

A táblázat teljes időigényének egysége `ns`; az egyes munkamenetre jutó időigényt a munkamenetek számával egyenletesen elosztva számítjuk.

| Munkamenetek száma |    Teljes időigény | Munkamenetenként |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP és TCP

A táblázat késleltetési egysége `µs`, szállítási egysége `MiB/s`.

| Referencia                 |  Késleltetés |  Szállítás |
| -------------------- | ----: | ----: |
| UDP 64×1380 csomagos adás-vétel | 352.0 | 239.3 |
| TCP visszahurok-kétirányú, 1380 B  |  37.2 |  70.8 |

#### Értékelési módszertan

A GRO megosztott útvonala 44 szegmensre szeletel egy túlméretezett csomagot, a másolós útvonal ugyanakkora bájtmennyiséget másol; az oldal-pool és a heap útvonala egy-egy 1380 bájtos seal/open műveletet hajt végre. Az UDP-referencia minden körben 64 darab 1380 bájtos adatgrammot küld, majd mindet vissza is fogadja; a TCP-referencia egy teljes kétirányú üzenetváltást hajt végre a visszahurok-csatlakozáson; az időzített körök 1, 64, 1024 és 10000 munkamenet mellett egy-egy alkalommal végrehajtják az upsertet és a lejárati idő szerinti beolvasást.

#### Újratermelés

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
