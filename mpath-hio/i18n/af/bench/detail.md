### Lokale end-aan-eind-vergelyking

Toetsomgewing: Apple M2 Max (12 kerne, 64 GiB), macOS aarch64; pariteit `0x325c8c49406cb3d4`.

#### Stroomdeurset

Eenheid in die tabel is `MiB/s`; hoe hoër die waarde, hoe beter. Die relatiewe verhouding is die huidige implementering gedeel deur die ooreenstemmende basislinimplementering:

| Implementering  | stream | Relatief teen mpath | Relatief teen tcp | Relatief teen quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Omgangsvertraging

Eenheid in die tabel is `µs`; hoe laer die waarde, hoe beter:

| Implementering  | P50 | P95 | Relatief teen mpath P50 | Relatief teen mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Opdragte om resultate te herhaal:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Oorspronklike data: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interne warm pad

Toetsdatum: 2026-12-01; Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nul-kopies en bladsypoele

Vertragingseenheid in die tabel is `ns`, deurseteenheid is `GiB/s`.

| Pad                    |   Vertraging |  Deurset |
| ----------------------- | -----: | ----: |
| GRO gedeelde nul-kopie, 44 segmente    |  187.2 | 302.0 |
| GRO-kopie, 44 segmente          | 1590.4 |  35.6 |
| Bladsypoele seal/open, 1380 B   |  183.6 |   7.0 |
| Heap-kopie seal/open, 1380 B |  179.3 |   7.2 |

GRO-deurset word bereken op grond van die aantal gesnyde of gekopieerde grepe, sonder latere protokolverwerking; sowel die bladsypoele- as die heap-pade sluit een volledige seal/open in.

#### Tydgeskakelde wiel

Eenheid vir totale duur in die tabel is `ns`; die duur per sessie word gelykop oor die aantal sessies verdeel.

| Aantal sessies |    Totale duur | Per sessie |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP en TCP

Vertragingseenheid in die tabel is `µs`, deurseteenheid is `MiB/s`.

| Basislyn                 |  Vertraging |  Deurset |
| -------------------- | ----: | ----: |
| UDP: batch-versending en -ontvangst, 64×1380 | 352.0 | 239.3 |
| TCP: omgang oor loopback, 1380 B  |  37.2 |  70.8 |

#### Toetsmetode

Die gedeelde GRO-pad sny slegs 44 oorgrote segmente, terwyl die kopiepad dieselfde aantal grepe kopieer; sowel die bladsypoele- as die heap-pade voltooi een seal/open van 1380 grepe. Die UDP-basislyn stuur in elke ronde 64 datagramme van 1380 grepe en ontvang hulle almal terug; die TCP-basislyn voltooi een omgang oor die loopback-verbinding; die tydgeskakelde wiel voer by onderskeidelik 1, 64, 1024 en 10000 sessies elk een upsert en verouderingsskandering uit.

#### Herhaling

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
