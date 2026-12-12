### Komparo ekzelo-ĝis-ekzelo sur la loka maŝino

Testa medio: Apple M2 Max (12 kernoj, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Flua trapoŝto

La unuo en la tabelo estas `MiB/s`; pli granda valoro estas pli bona. La relativa multiplikilo estas la nuna efektivigo dividita per la koncerna referenca efektivigo:

| Efektivigo  | stream | Rilate al mpath | Rilate al tcp | Rilate al quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Dueja prokrasto

La unuo en la tabelo estas `µs`; pli malgranda valoro estas pli bona:

| Efektivigo  | P50 | P95 | Rilate al mpath P50 | Rilate al mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Komandoj por reproduktado:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Originalaj datumoj: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interna varma vojo

Testa tempo: 2026-12-01; Apple M2 Max (12 kernoj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Senkopia kaj paĝpulo

La unuo de prokrasto en la tabelo estas `ns`, kaj la unuo de trapoŝto estas `GiB/s`.

| Vojo                    |   Prokrasto |  Trapoŝto |
| ----------------------- | -----: | ----: |
| GRO komuna senkopia, 44 segmentoj    |  187.2 | 302.0 |
| GRO kopio, 44 segmentoj          | 1590.4 |  35.6 |
| Paĝpulo sigelo/malfermo 1380 B   |  183.6 |   7.0 |
| Staka kopio sigelo/malfermo 1380 B |  179.3 |   7.2 |

La trapoŝto de GRO estas kalkulita laŭ la nombro de bajtoj ŝlititaj aŭ kopiitaj, sen la postaj protokolaj traktadoj; la paĝpulo kaj la staka vojo enhavas unu kompletan sigelon/malfermon.

#### Tempigita rado

La unuo de totala daŭro en la tabelo estas `ns`; la daŭro por ĉiu sesio estas egale dividita laŭ la nombro de sesioj.

| Nombro de sesioj |    Totala daŭro | Por sesio |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP kaj TCP

La unuo de prokrasto en la tabelo estas `µs`, kaj la unuo de trapoŝto estas `MiB/s`.

| Referenco                 |  Prokrasto |  Trapoŝto |
| -------------------- | ----: | ----: |
| UDP 64×1380 amasa send-recevo | 352.0 | 239.3 |
| TCP cikla konekto, dueja prokrasto 1380 B  |  37.2 |  70.8 |

#### Testmetodo

La komuna GRO-vojo nur ŝlitas 44 segmentojn de superpaketo, dum la kopiva vojo kopias la saman nombron da bajtoj; la paĝpulo kaj la staka vojo plenumas unu kompletan sigelon/malfermon de 1380 bajtoj. La UDP-referenco sendas 64 datagramojn de 1380 bajtoj ĉion rondon kaj ricevas ilin ĉiujn; la TCP-referenco plenumas unu duejan prokraston sur cikla konekto; la tempigita rado plenumas unu upsert kaj unu eksvalidiĝan skanon por 1, 64, 1024 kaj 10000 sesioj.

#### Reproduktado

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
