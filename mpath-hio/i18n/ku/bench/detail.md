### Berawindana dawî-bi-dawî ya cîhî

Jîngeha nirxandinê: Apple M2 Max (12 navok, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Kapasîteya herikînê

Yekîneya di tabloyê de `MiB/s` e; nirxên mezintir baştir in. Rêjeya nisbî, encama pêkanîna heyî ye ku bi pêkanîna bingehîn a têkildar hatiye dabeşkirin:

| Pêkanîn  | stream | nisbî bi mpath | nisbî bi tcp | nisbî bi quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Derengiya çûyîn-vehatinê

Yekîneya di tabloyê de `µs` e; nirxên biçûktir baştir in:

| Pêkanîn  | P50 | P95 | nisbî bi mpath P50 | nisbî bi mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Fermana dubarekirinê:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Daneyên orîjînal: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Rêçalên germ ên hundirîn

Dema nirxandinê: 2026-12-01; Apple M2 Max (12 navok, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Sifirkopîkirin û kengava rûpelan

Di tabloyê de yekîneya derengiyê `ns` û ya kapasîteyê `GiB/s` e.

| Rêçal                    |   Derengî |  Kapasîte |
| ----------------------- | -----: | ----: |
| GRO parvekirina sifirkopîkirinê 44 parçe    |  187.2 | 302.0 |
| GRO kopîkirin 44 parçe          | 1590.4 |  35.6 |
| Kengava rûpelan seal/open 1380 B   |  183.6 |   7.0 |
| Kopîkirina heapê seal/open 1380 B |  179.3 |   7.2 |

Kapasîteya GRO li gorî hejmara baytên parçekirî an kopîkirî tê hesabkirin û pêvajoya protokola paşîn tê de nîne; her du rêçalên kengava rûpelan û heapê yek car seal/open-a temam dihewînin.

#### Dora demkî

Di tabloyê de yekîneya dema giştî `ns` e; dema her civînê li gorî hejmara civînan hatiye parvekirin.

| Hejmara civînan |    Dema giştî | Her civîn |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP û TCP

Di tabloyê de yekîneya derengiyê `µs` û ya kapasîteyê `MiB/s` e.

| Bingehîn                 |  Derengî |  Kapasîte |
| -------------------- | ----: | ----: |
| UDP 64×1380 şandin-wergirtina komî | 352.0 | 239.3 |
| TCP çûyîn-vehatina loopback 1380 B  |  37.2 |  70.8 |

#### Rêbaza nirxandinê

Rêçala parvekirî ya GRO tenê pakêta mezin a 44 parçeyan parçe dike, rêçala kopîkirinê heman baytan kopî dike; her du rêçalên kengava rûpelan û heapê yek car seal/open-a 1380 baytan temam dikin. Di bingeha UDP de, di her dorê de 64 datagramên 1380 baytan tên şandin û hemû tên vegerandin; di bingeha TCP de, li ser girêdana loopback yek çûyîn-vehatin tê temamkirin; di dora demkî de, li ser 1, 64, 1024 û 10000 civînan her yek carekê upsert û skanek ji bo dema derbasbûyî tê kirin.

#### Dubarekirin

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
