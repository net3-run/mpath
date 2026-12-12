### Lokal ende-til-ende-sammenligning

Testmiljø: Apple M2 Max (12 kjerner, 64 GiB), macOS aarch64; paritet `0x325c8c49406cb3d4`.

#### Streamgjennomstrømning

Enheten i tabellen er `MiB/s`; jo høyere verdi, desto bedre. Den relative faktoren er den aktuelle implementasjonen dividert med den tilsvarende referanseimplementasjonen:

| Implementasjon  | stream | Relativt mpath | Relativt tcp | Relativt quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Toveis forsinkelse

Enheten i tabellen er `µs`; jo lavere verdi, desto bedre:

| Implementasjon  | P50 | P95 | Relativt mpath P50 | Relativt mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Kommando for reprodusering:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Rådata: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Intern varm sti

Testdato: 2026-12-01; Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nullkopiering og sidesett

Enheter i tabellen: forsinkelse `ns`, gjennomstrømning `GiB/s`.

| Sti                    |   Forsinkelse |  Gjennomstrømning |
| ----------------------- | -----: | ----: |
| GRO delt nullkopiering, 44 segmenter    |  187.2 | 302.0 |
| GRO kopiering, 44 segmenter          | 1590.4 |  35.6 |
| Sidesett seal/open 1380 B   |  183.6 |   7.0 |
| Hukopiering seal/open 1380 B |  179.3 |   7.2 |

GRO-gjennomstrømningen beregnes ut fra antall bytes som deles opp eller kopieres, uten den etterfølgende protokollbehandlingen. Både sidesetts- og heap-stiene omfatter én fullstendig seal/open.

#### Tidsstyrte hjul

Enheten for samlet tid i tabellen er `ns`; tiden per økt er fordelt likt over antall økter.

| Antall økter |    Samlet tid | Per økt |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP og TCP

Enheter i tabellen: forsinkelse `µs`, gjennomstrømning `MiB/s`.

| Referanse                 |  Forsinkelse |  Gjennomstrømning |
| -------------------- | ----: | ----: |
| UDP 64×1380 batchsend/-mottak | 352.0 | 239.3 |
| TCP toveis loopback 1380 B  |  37.2 |  70.8 |

#### Testmetode

Den delte GRO-stien deler bare opp én jattepakke i 44 segmenter, mens kopieringsstien kopierer samme antall bytes. Både sidesetts- og heap-stiene utfører én fullstendig seal/open på 1380 bytes. I UDP-referansen sendes 64 datapakker på 1380 bytes i hver runde, og alle mottas. I TCP-referansen utføres én toveis overføring over en loopback-tilkobling. Tidsstyrte hjul utfører én upsert og én utløpskontroll ved henholdsvis 1, 64, 1024 og 10000 økter.

#### Reprodusering

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
