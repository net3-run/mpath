### Lokale end-to-end-vergelijking

Testomgeving: Apple M2 Max (12 cores, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Stroomdoorvoer

Eenheid in de tabel: `MiB/s`; hoe hoger de waarde, hoe beter. De relatieve factor is de huidige implementatie gedeeld door de corresponderende basisimplementatie:

| Implementatie  | stream | Relatief t.o.v. mpath | Relatief t.o.v. tcp | Relatief t.o.v. quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Roundtriptijd

Eenheid in de tabel: `µs`; hoe lager de waarde, hoe beter:

| Implementatie  | P50 | P95 | Relatief t.o.v. mpath P50 | Relatief t.o.v. mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Reproduceercommando:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Oorspronkelijke gegevens: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interne hot path

Testtijd: 2026-12-01; Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy en paginapool

Eenheid voor vertraging in de tabel: `ns`; eenheid voor doorvoer: `GiB/s`.

| Pad                    |   Vertraging |  Doorvoer |
| ----------------------- | -----: | ----: |
| GRO gedeelde zero-copy, 44 segmenten    |  187.2 | 302.0 |
| GRO kopie, 44 segmenten          | 1590.4 |  35.6 |
| Paginapool seal/open 1380 B   |  183.6 |   7.0 |
| Heap-kopie seal/open 1380 B |  179.3 |   7.2 |

De GRO-doorvoer wordt berekend op basis van het aantal gesliced of gekopieerde bytes, exclusief latere protocolverwerking; zowel het paginapool- als het heap-pad bevat één volledige seal/open.

#### Timer-wiel

Eenheid voor de totale duur in de tabel: `ns`; de duur per sessie wordt gelijkmatig verdeeld over het aantal sessies.

| Aantal sessies |    Totale duur | Per sessie |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP en TCP

Eenheid voor vertraging in de tabel: `µs`; eenheid voor doorvoer: `MiB/s`.

| Basis                 |  Vertraging |  Doorvoer |
| -------------------- | ----: | ----: |
| UDP batch verzenden en ontvangen, 64×1380 | 352.0 | 239.3 |
| TCP roundtrip over loopback, 1380 B  |  37.2 |  70.8 |

#### Testmethode

Het gedeelde GRO-pad sliceert alleen 44 segmenten van een superpakket; het kopieepad kopieert dezelfde bytes. Zowel het paginapool- als het heap-pad voeren één seal/open van 1380 bytes uit. De UDP-basis test verzendt in elke ronde 64 datagrammen van 1380 bytes en ontvangt ze allemaal terug; de TCP-basis test voert één roundtrip uit over een loopback-verbinding; het timer-wiel voert bij 1, 64, 1024 en 10000 sessies telkens één upsert en één verouderingsscan uit.

#### Reproductie

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
