### Kohaliku masina lõpust lõpuni võrdlus

Hindamiskeskkond: Apple M2 Max (12 tuuma, 64 GiB), macOS aarch64; pariteet `0x325c8c49406cb3d4`.

#### Voo läbilaskevõime

Tabeli ühik on `MiB/s`, mida suurem väärtus, seda parem. Suhteline kordaja on praeguse teostuse jagatis vastava baasteostusega:

| Teostus  | stream | suhteline mpath | suhteline tcp | suhteline quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Edasi-tagasi viivitus

Tabeli ühik on `µs`, mida väiksem väärtus, seda parem:

| Teostus  | P50 | P95 | suhteline mpath P50 | suhteline mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Taasesitamise käsk:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Algandmed: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Sisemine kuum tee

Hindamisaeg: 2026-12-01; Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nullkoopia ja lehehõiv

Tabeli viivituse ühik on `ns`, läbilaskevõime ühik `GiB/s`.

| Tee                    |   Viivitus |  Läbilaskevõime |
| ----------------------- | -----: | ----: |
| GRO jagatud nullkoopia 44 lõiku    |  187.2 | 302.0 |
| GRO kopeerimine 44 lõiku          | 1590.4 |  35.6 |
| Lehehõiv seal/open 1380 B   |  183.6 |   7.0 |
| Hunnikukoopia seal/open 1380 B |  179.3 |   7.2 |

GRO läbilaskevõime arvutatakse lõigatud või kopeeritud baitide arvu järgi, järgnevat protokollitöötlust hõlmamata; lehehõivu ja hunniku tee hõlmavad mõlemad üht täielikku seal/open toimingut.

#### Ajastatud tsükkel

Tabeli kogukulu ühik on `ns`, seansi kohta kuluv aeg jaotatakse seansside arvu vahel võrdselt.

| Seansside arv |    Kogukulu | Seansi kohta |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP ja TCP

Tabeli viivituse ühik on `µs`, läbilaskevõime ühik `MiB/s`.

| Baas                 |  Viivitus |  Läbilaskevõime |
| -------------------- | ----: | ----: |
| UDP 64×1380 hulgasaatmine ja -vastuvõtt | 352.0 | 239.3 |
| TCP tagasiside edasi-tagasi 1380 B  |  37.2 |  70.8 |

#### Hindamismeetod

GRO jagatud tee lõikab ainult 44 lõigust ülipaketti, kopeerimistee kopeerib samad baidid; lehehõivu ja hunniku tee täidavad mõlemad ühe 1380-baidise seal/open toimingu. UDP baas saadab igas voorus 64 1380-baidist andmepaketti ja võtab need kõik vastu; TCP baas teeb tagasisideühendusel ühe edasi-tagasi käigu; ajastatud tsükkel teeb 1, 64, 1024 ja 10000 seansi korral igaüks ühe upserti ja aegumisskaneerimise.

#### Taasesitamine

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
