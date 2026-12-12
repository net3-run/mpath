### Comparáid end-to-end áitiúil

Comhshaol measúnaithe: Apple M2 Max (12 chroí, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Torthaí sreafa

Is é `MiB/s` an t-aonad sa tábla; dá airde an luach, is ea is fearr. Is é an cóimheas coibhneasta an cur síos reatha roinnte ar an gcur síos tagartha comhfhreagrach:

| Cur síos  | stream | coibhneasta le mpath | coibhneasta le tcp | coibhneasta le quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Moill dul is filleadh

Is é `µs` an t-aonad sa tábla; dá ísle an luach, is ea is fearr:

| Cur síos  | P50 | P95 | coibhneasta le mpath P50 | coibhneasta le mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Orduithe atáirgthe:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Sonraí bunaidh: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Conair theasa inmheánach

Am measúnaithe: 2026-12-01; Apple M2 Max (12 chroí, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Neamhchóipeáil agus carnadh leathanach

Is é `ns` an t-aonad moille sa tábla, agus is é `GiB/s` an t-aonad toraidh.

| Conair                    |   Moill |  Toradh |
| ----------------------- | -----: | ----: |
| GRO comhroinnte neamhchóipeáil 44 mhír    |  187.2 | 302.0 |
| GRO cóipeáil 44 mhír          | 1590.4 |  35.6 |
| Carnadh leathanach seal/open 1380 B   |  183.6 |   7.0 |
| Cóipeáil chuir seal/open 1380 B |  179.3 |   7.2 |

Ríomhtar toradh GRO de réir líon na mbeart a roinntear nó a chóipeáiltear, gan próiseáil phrotacail ina dhiaidh sin a chur san áireamh; cuimsíonn an carnadh leathanach agus an conair chuir araon aon seal/open iomlán amháin.

#### Rótaí ama

Is é `ns` an t-aonad don iomlán ama sa tábla; roinntear am gach seisiúin go cothrom de réir líon na seisiún.

| Líon seisiún |    Iomlán ama | Gach seisiún |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP agus TCP

Is é `µs` an t-aonad moille sa tábla, agus is é `MiB/s` an t-aonad toraidh.

| Tagarmharc                 |  Moill |  Toradh |
| -------------------- | ----: | ----: |
| UDP 64×1380 seoladh is glacadh buaice | 352.0 | 239.3 |
| TCP filleadh timpeall 1380 B  |  37.2 |  70.8 |

#### Modh measúnaithe

Roinntear an conair chomhroinnte GRO i 44 mhír tharphacáiste amháin, agus cóipeáiltear an líon céanna beart ag an gconair chóipeála; déantar aon seal/open 1380 beart iomlán amháin ag an gconair chuir agus ag an gconair leathanach araon. Sa bhunús UDP, seoltar 64 dhátafhráma 1380 beart i ngach babhta agus glactar leo go léir ar ais; sa bhunús TCP, déantar aon dul is filleadh amháin ar an gceangal timpeall; sa róta ama, déantar aon upsert agus aon scanadh éaga amháin ag 1, 64

#### Athshocru

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
