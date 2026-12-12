### Paikallinen päästä päähän -vertailu

Arviointiympäristö: Apple M2 Max (12 ydintä, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Suoratoiston läpäisykyky

Taulukossa yksikkö on `MiB/s`; suurempi arvo on parempi. Suhteellinen kerroin saadaan jakamalla nykyinen toteutus vastaavalla vertailutoteutuksella:

| Toteutus  | stream | suhteellinen mpath | suhteellinen tcp | suhteellinen quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Meno-paluuviive

Taulukossa yksikkö on `µs`; pienempi arvo on parempi:

| Toteutus  | P50 | P95 | suhteellinen mpath P50 | suhteellinen mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Toistokomennot:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Alkuperäiset tiedot: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Sisäinen nopea polku

Arviointiaika: 2026-12-01; Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nollakopiointi ja sivupooli

Taulukossa viiveen yksikkö on `ns` ja läpäisykyvyn yksikkö `GiB/s`.

| Polku                    |   Viive |  Läpäisykyky |
| ----------------------- | -----: | ----: |
| GRO:n jaettu nollakopiointi, 44 osaa    |  187.2 | 302.0 |
| GRO:n kopiointi, 44 osaa          | 1590.4 |  35.6 |
| Sivupoolin seal/open, 1380 B   |  183.6 |   7.0 |
| Pinon kopiointi, seal/open, 1380 B |  179.3 |   7.2 |

GRO:n läpäisykyky lasketaan siivutettujen tai kopioitujen bajttien perusteella eikä sisällä myöhempää protokollakäsittelyä; sekä sivupooli- että pinopoluilla suoritetaan yksi täydellinen seal/open.

#### Ajoitetut kierrokset

Taulukossa kokonaiskeston yksikkö on `ns`, ja kunkin istunnon aika jaetaan tasaisesti istuntojen määrällä.

| Istuntojen määrä |    Kokonaiskesto | per istunto |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP ja TCP

Taulukossa viiveen yksikkö on `µs` ja läpäisykyvyn yksikkö `MiB/s`.

| Vertailu                 |  Viive |  Läpäisykyky |
| -------------------- | ----: | ----: |
| UDP:n 64×1380:n erälähetys ja -vastaanotto | 352.0 | 239.3 |
| TCP:n silmukkamenopaluu, 1380 B  |  37.2 |  70.8 |

#### Arviointimenetelmä

GRO:n jaetulla polulla siivutetaan vain 44-osainen ylipaketti, ja kopiointipolulla kopioidaan sama määrä bajteja; sekä sivupooli- että pinopoluilla suoritetaan yksi 1380 bajtin seal/open. UDP-vertailussa lähetetään kullakin kierroksella 64 kappaletta 1380 bajtin datagrammeja ja vastaanotetaan ne kaikki takaisin; TCP-vertailussa suoritetaan yksi menopaluu silmukkayhteydellä; ajoitetuissa kierroksissa suoritetaan yksi upsert ja vanhentumiskartoitus 1:n, 64:n, 1024:n ja 10000 istunnon kohdalla.

#### Toistaminen

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
