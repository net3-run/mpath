### Ulinganisho wa mwisho-kwa-mwisho kompyuta hii

Mazingira ya tathmini: Apple M2 Max (kiini 12, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Upitishaji wa mtiririko

Kitengo katika jedwali ni `MiB/s`; thamani kubwa zaidi ni bora zaidi. Kiwango cha ukilinganisha ni utekelezaji wa sasa kigawanywe na utekelezaji husika wa kigezo:

| Utekelezaji  | stream | ukilinganisha na mpath | ukilinganisha na tcp | ukilinganisha na quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Ucheleweshaji wa kwenda-kurudi

Kitengo katika jedwali ni `µs`; thamani ndogo zaidi ni bora zaidi:

| Utekelezaji  | P50 | P95 | ukilinganisha na mpath P50 | ukilinganisha na mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Amaizi ya kuzalisha upya:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Data asili: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Njia ya ndani yenye joto

Wakati wa tathmini: 2026-12-01; Apple M2 Max (kiini 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Kupitisha bila nakala na hifadhi ya kurasa

Kitengo cha ucheleweshaji katika jedwali ni `ns`, na cha upitishaji ni `GiB/s`.

| Njia                    |   Ucheleweshaji |  Upitishaji |
| ----------------------- | -----: | ----: |
| GRO: kupitisha bila nakala kwa pamoja, vipande 44    |  187.2 | 302.0 |
| GRO: nakala, vipande 44          | 1590.4 |  35.6 |
| Hifadhi ya kurasa: seal/open 1380 B   |  183.6 |   7.0 |
| Nakala ya heap: seal/open 1380 B |  179.3 |   7.2 |

Upitishaji wa GRO huhesabiwa kwa idadi ya baiti zilizogawanywa au kuzalidwa, bila kujumuisha uchakataji wa baadaye wa itifaki; njia za hifadhi ya kurasa na heap zote zinaujumuisha mchakato kamili mmoja wa seal/open.

#### Gurudumu la muda

Kitengo cha muda wa jumla katika jedwali ni `ns`; muda wa kila mkao hugawanywa kwa sawa kulingana na idadi ya mikao.

| Idadi ya mikao |    Muda wa jumla | Kila mkao |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP na TCP

Kitengo cha ucheleweshaji katika jedwali ni `µs`, na cha upitishaji ni `MiB/s`.

| Kigezo                 |  Ucheleweshaji |  Upitishaji |
| -------------------- | ----: | ----: |
| UDP: utumiaji na upokeaji wa jumla 64×1380 | 352.0 | 239.3 |
| TCP: safari ya kwenda-kurudi ya mzunguko ndani 1380 B  |  37.2 |  70.8 |

#### Mbinu za tathmini

Njia ya pamoja ya GRO inagawanya tu kifurushi kilichozidi kuwa vipande 44, huku njia ya nakala ikizalida idadi hiyo hiyo ya baiti; njia za hifadhi ya kurasa na heap zote zinaukamilisha mchakato mmoja kamili wa seal/open wa baiti 1380. Kwa kigezo cha UDP, kila mzunguko hutuma datagramu 64 za baiti 1380 na kuzipokea zote; kwa kigezo cha TCP, mzunguko mmoja wa kwenda-kurudi hukamilishwa kwenye muunganisho wa mzunguko ndani; kwa gurudumu la muda, upsert na ukaguzi wa kuthibitisha muda hutekelezwa mara moja kwenye mikao 1, 64, 1024 na 10000.

#### Kuzalisha upya

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
