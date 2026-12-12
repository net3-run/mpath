### Tokiko muturretik muturrerako konparazioa

Ebaluazio-ingurunea: Apple M2 Max (12 nukleo, 64 GiB), macOS aarch64; paritatea `0x325c8c49406cb3d4`.

#### Fluxuaren zama-ahalmena

Taulako unitatea `MiB/s` da; zenbaki handiagoa, hobe. Erlatibotasun-faktorea implementazioak egungo balioa dagokion oinarri-implantazioaren balioaz zatituz lortzen da:

| Implementazioa  | stream | mpath-rekiko erlatiboa | tcp-rekiko erlatiboa | quinn-rekiko erlatiboa |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Bidai-biziko atzerapena

Taulako unitatea `µs` da; zenbaki txikiagoa, hobe:

| Implementazioa  | P50 | P95 | mpath-eko P50-rekiko erlatiboa | mpath-eko P95-rekiko erlatiboa |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Berreraikitzeko komandoa:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Datu jatorrizkoak: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Barne-bide beroa

Ebaluazioaren data: 2026-12-01; Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-kopia eta orri-biltegia

Taulako atzerapenaren unitatea `ns` da, eta zama-ahalmenarena `GiB/s`.

| Bidea                    |   Atzerapena |  Zama-ahalmena |
| ----------------------- | -----: | ----: |
| GRO partekatutako zero-kopia, 44 segmentu    |  187.2 | 302.0 |
| GRO kopiatua, 44 segmentu          | 1590.4 |  35.6 |
| Orri-biltegiko seal/open, 1380 B   |  183.6 |   7.0 |
| Pileko kopiatutako seal/open, 1380 B |  179.3 |   7.2 |

GROren zama-ahalmena zatiki edo kopia bakoitzaren byte-kopuruaren arabera kalkulatzen da, ondorengo protokolo-prozesamendua barne hartu gabe; orri-biltegiaren eta pileko bideek, bakoitzak, seal/open oso bat egiten du.

#### Denbora-zikloa

Taulako denbora-osoko unitatea `ns` da; saio bakoitzeko denbora saioen kopuruaren arabera banatzen da.

| Saioen kopua |    Denbora osoa | Saio bakoitzekoa |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP eta TCP

Taulako atzerapenaren unitatea `µs` da, eta zama-ahalmenarena `MiB/s`.

| Oinarria                 |  Atzerapena |  Zama-ahalmena |
| -------------------- | ----: | ----: |
| UDP 64×1380, bidalketa eta jasotze multzoka | 352.0 | 239.3 |
| TCP itzulerako bidai-biziko 1380 B  |  37.2 |  70.8 |

#### Ebaluazio-metodoa

GRO bide partekatuak 44 segmentuko pakete handi bat baino ez du zatitzen; kopiatzeko bideak byte kopuru bera kopiatzen du. Orri-biltegiaren eta pileko bideek 1380 byteko seal/open bat osatzen dute. UDP oinarriak 1380 byteko 64 datagrama bidaltzen ditu ziklo bakoitzean, eta guztiak jasotzen ditu; TCP oinarriak itzulerako konexio batean bidai-biziko komunikazio oso bat egiten du; denbora-zikloak, berriz, 1, 64, 1024 eta 10000 saiorekin, upsert bat eta zaharkitze-eskaner bat exekutatzen ditu.

#### Berreraikuntza

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
