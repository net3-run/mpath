### Innanbils end-to-end-samanburður

Matsumhverfi: Apple M2 Max (12 kjarnar, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Streymisþróttur

Einingin í töflunni er `MiB/s`; því hærri tölurnar, því betra. Hlutfallslegur margfeldisstuðull er núverandi útfærsla deilt með samsvarandi viðmiðunarútfærslu:

| Útfærsla | stream | hlutfall af mpath | hlutfall af tcp | hlutfall af quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Tvíhliða seinkun

Einingin í töflunni er `µs`; því lægri tölurnar, því betra:

| Útfærsla | P50 | P95 | hlutfall af mpath P50 | hlutfall af mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Fyrirskipan til endurgerðar:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Upprunalegar gögn: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Innanbils heit leið

Matsstund: 2026-12-01; Apple M2 Max (12 kjarnar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Núllafritun og síðubútur

Seinkuneining í töflunni er `ns` og þróttuneining er `GiB/s`.

| Leið |   seinkun |  þróttur |
| ----------------------- | -----: | ----: |
| Sameiginleg núllafritun með GRO, 44 segment |  187.2 | 302.0 |
| Afritun með GRO, 44 segment | 1590.4 |  35.6 |
| Síðubútur, seal/open, 1380 B |  183.6 |   7.0 |
| Afritun úr haugi, seal/open, 1380 B |  179.3 |   7.2 |

Þróttur GRO er reiknaður út frá fjölda baita í skurðum eða afritum og tekur ekki til síðari samskiptavinnslu; bæði síðubúts- og haugaleiðirnar innihalda eitt fullt seal/open.

#### Tímasett hjól

Heildartímaleining í töflunni er `ns` og tími fyrir hverja sess er deilt jafnt eftir fjölda sessa.

| Fjöldi sessa |    heildartími | fyrir hverja sess |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP og TCP

Seinkuneining í töflunni er `µs` og þróttuneining er `MiB/s`.

| Viðmiðun |  seinkun |  þróttur |
| -------------------- | ----: | ----: |
| UDP, 64×1380, fjöldusending/móttaka | 352.0 | 239.3 |
| TCP, tvíhliða sending 1380 B í hringrás |  37.2 |  70.8 |

#### Matsaðferð

Sameiginlega GRO-leiðin skurðar aðeins 44 segment úr jumbupökkum en afritunarleiðin afritar sömu fjölda baita; bæði síðubúts- og haugaleiðirnar klára eitt fullt 1380-baita seal/open. Í UDP-viðmiðuninni eru 64 1380-baita skilaboð send í hverri umferð og öll tekin við; TCP-viðmiðunin klærir eina tvíhliða sendingu yfir hringtengingu; tímasetta hjólið keyrir eitt upsert og eina úreltuskönnun við 1, 64, 1024 og 10000 sessi.

#### Endurgerð

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
