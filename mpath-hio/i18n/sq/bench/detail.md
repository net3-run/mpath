### Krahasim end-to-end lokal

Ambienti i vlerësimit: Apple M2 Max (12 bërthama, 64 GiB), macOS aarch64; pariteti `0x325c8c49406cb3d4`.

#### Kapaciteti i rrjedhës

Njësia në tabelë është `MiB/s`; sa më i lartë numri, aq më mirë. Shkalla relative është zbatimi aktual pjesëtuar me zbatimin bazë përkatës:

| Zbatimi | stream | relative ndaj mpath | relative ndaj tcp | relative ndaj quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Vonesa e udhëtimit të dyfishtë

Njësia në tabelë është `µs`; sa më i vogël numri, aq më mirë:

| Zbatimi | P50 | P95 | relative ndaj mpath P50 | relative ndaj mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Urdhri për riprodhim:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Të dhënat origjinale: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Rruga e brendshme e nxehtë

Koha e vlerësimit: 2026-12-01; Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy dhe grupi i faqeve

Njësia e vonesës në tabelë është `ns`, ndërsa ajo e kapacitetit është `GiB/s`.

| Rruga | Vonesa | Kapaciteti |
| ----------------------- | -----: | ----: |
| GRO zero-copy i përbashkët 44 segmente | 187.2 | 302.0 |
| GRO kopjim 44 segmente | 1590.4 | 35.6 |
| Grupi i faqeve seal/open 1380 B | 183.6 | 7.0 |
| Kopjim në heap seal/open 1380 B | 179.3 | 7.2 |

Kapaciteti i GRO llogaritet sipas numrit të bajtëve të segmentuar ose të kopjuar, pa përfshirë përpunimin e mëvonshëm të protokollit; rruga e grupit të faqeve dhe ajo e heap-it përfshijnë të dyja një cikël të plotë seal/open.

#### Rrota e kohëmatësit

Njësia e kohës totale në tabelë është `ns`; koha për seancë ndahet në mënyrë të barabartë sipas numrit të seancave.

| Numri i seancave | Koha totale | Për seancë |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP dhe TCP

Njësia e vonesës në tabelë është `µs`, ndërsa ajo e kapacitetit është `MiB/s`.

| Baza krahasimore | Vonesa | Kapaciteti |
| -------------------- | ----: | ----: |
| UDP 64×1380 dërgim/marrje në grup | 352.0 | 239.3 |
| TCP udhëtim i dyfishtë loopback 1380 B | 37.2 | 70.8 |

#### Metoda e vlerësimit

Rruga e përbashkët e GRO segmenton vetëm superpaketën me 44 segmente, ndërsa rruga e kopjimit kopjon të njëjtët bajtë; rruga e grupit të faqeve dhe ajo e heap-it përfundojnë të dyja një cikël seal/open prej 1380 bajtësh. Pika bazë UDP dërgon 64 datagramë prej 1380 bajtësh në çdo raund dhe i merr të gjithë; pika bazë TCP kryen një udhëtim të dyfishtë në një lidhje loopback; rrota e kohëmatësit ekzekuton nga një upsert dhe një skanim skadence për 1, 64, 1024 dhe 10000 seanca.

#### Riprodhimi

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
