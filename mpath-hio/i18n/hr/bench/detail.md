### Usporedba od kraja do kraja na istom stroju

Sredina za testiranje: Apple M2 Max (12 jezgri, 64 GiB), macOS aarch64; paritet `0x325c8c49406cb3d4`.

#### Protok toka

Jedinice u tablici: `MiB/s`; veća vrijednost znači bolje. Relativni omjer predstavlja trenutnu implementaciju podijeljenu odgovarajućom referentnom implementacijom:

| Implementacija | stream | relativno prema mpath | relativno prema tcp | relativno prema quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latencija povratne putanje

Jedinice u tablici: `µs`; manja vrijednost znači bolje:

| Implementacija | P50 | P95 | relativno prema mpath P50 | relativno prema mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Naredba za ponavljanje rezultata:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Izvorni podaci: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interni vrući put

Vrijeme testiranja: 2026-12-01; Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Kopiranje nula bajtova i spremnik stranica

Jedinice latencije u tablici: `ns`; jedinice protoka: `GiB/s`.

| Put | Latencija | Protok |
| ----------------------- | -----: | ----: |
| GRO dijeljeno kopiranje nula bajtova, 44 segmenta | 187.2 | 302.0 |
| GRO kopiranje, 44 segmenta | 1590.4 | 35.6 |
| Spremnik stranica seal/open 1380 B | 183.6 | 7.0 |
| Kopiranje na hrpi seal/open 1380 B | 179.3 | 7.2 |

Protok GRO-a računa se prema broju bajtova u rezovima ili kopijama, bez naknadne obrade protokola; putovi spremnika stranica i hrpe uključuju po jedan cjelovit postupak seal/open.

#### Vremenski ciklusi

Jedinica ukupnog trajanja u tablici: `ns`; trajanje po sesiji izračunato prosječnom podjelom na broj sesija.

| Broj sesija | Ukupno trajanje | Po sesiji |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP i TCP

Jedinice latencije u tablici: `µs`; jedinice protoka: `MiB/s`.

| Referentni test | Latencija | Protok |
| -------------------- | ----: | ----: |
| UDP 64×1380 grupni prijenos i primanje | 352.0 | 239.3 |
| TCP povratna putanja 1380 B | 37.2 | 70.8 |

#### Metoda testiranja

Put GRO-a za dijeljenje samo reže paket veći od 44 segmenta, dok put kopiranja kopira isti broj bajtova; putovi spremnika stranica i hrpe obavljaju po jedan postupak seal/open za 1380 bajtova. Referentni test UDP-a u svakoj rundi šalje 64 datagrama od 1380 bajtova i prima ih sve natrag; referentni test TCP-a obavlja jednu povratnu putanju na petlji; vremenski ciklusi izvršavaju po jedan upsert i skeniranje isteknutih sesija pri 1, 64, 1024 i 10000 sesija.

#### Ponavljanje rezultata

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
