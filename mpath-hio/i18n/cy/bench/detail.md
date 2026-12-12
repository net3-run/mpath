### Cymhariaeth pen i ben ar y peiriant lleol

Amgylchedd asesu: Apple M2 Max (12 craidd, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Sbwriel llif

Uned y tabl yw `MiB/s`; po fwyaf yw'r gwerth, gorau yw. Y ffracsiwn cymharol yw'r gweithrediad presennol wedi'i rannu â'r gweithrediad sefydlog cyfatebol:

| Gweithrediad  | llif | cymharol â mpath | cymharol â tcp | cymharol â quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Oedi mynd a dychwelyd

Uned y tabl yw `µs`; po lai yw'r gwerth, gorau yw:

| Gweithrediad  | P50 | P95 | cymharol â mpath P50 | cymharol â mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Gorchymyn ail-greu:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Data gwreiddiol: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Llwybr poeth mewnol

Amser asesu: 2026-12-01; Apple M2 Max (12 craidd, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Sero-copi a phwll tudalennau

Uned yr oedi yn y tabl yw `ns`, ac uned y sbwriel yw `GiB/s`.

| Llwybr                    |   Oedi |  Sbwriel |
| ----------------------- | -----: | ----: |
| GRO rhannu sero-copi 44 segment    |  187.2 | 302.0 |
| GRO copïo 44 segment          | 1590.4 |  35.6 |
| Pwll tudalennau seal/open 1380 B   |  183.6 |   7.0 |
| Copïo stac seal/open 1380 B |  179.3 |   7.2 |

Cyfrifir sbwriel GRO yn ôl nifer y byciau a ddyllir neu a gopïir, heb ymdriniaeth protocol dilynol; mae'r llwybrau pwll tudalennau a stac yn cynnwys un seal/open cyflawn ym mhob un.

#### Olwyn amserio

Uned y cyfanswm amser yn y tabl yw `ns`; rhannir amser pob sesiwn yn gyfartal yn ôl nifer y sesiynau.

| Nifer y sesiynau |    Cyfanswm amser | Fesul sesiwn |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP a TCP

Uned yr oedi yn y tabl yw `µs`, ac uned y sbwriel yw `MiB/s`.

| Seilwaith                 |  Oedi |  Sbwriel |
| -------------------- | ----: | ----: |
| UDP 64×1380 anfon a derbyn mewn lluosrif | 352.0 | 239.3 |
| TCP cylchdroi mynd a dychwelyd 1380 B  |  37.2 |  70.8 |

#### Dulliau asesu

Dim ond 44 segment o becynnau jumbo y mae llwybr rhannu GRO yn eu dyllu, tra bod y llwybr copïo yn copïo'r un nifer o ficiau; mae'r llwybrau pwll tudalennau a stac yn cwblhau un seal/open 1380 bait ym mhob un. Yn y seilwaith UDP, anfonir 64 datganiad 1380 bait ym mhob rownd a'u haildderbyn i gyd; yn y seilwaith TCP, cwblheir un daith mynd a dychwelyd ar y cysylltiad cylchdroi; yn yr olwyn amserio, gweithredir un upsert ac un sgan dyddiad dod i ben ar 1, 64, 1024 ac 10000 o sesiynau.

#### Ail-greu

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
