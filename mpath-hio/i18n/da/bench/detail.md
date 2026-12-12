### Lokal ende-til-ende-sammenligning

Testmiljø: Apple M2 Max (12 kerner, 64 GiB), macOS aarch64; paritet `0x325c8c49406cb3d4`.

#### Gennemstrømning af streams

Enheden i tabellen er `MiB/s`; jo højere værdi, desto bedre. Den relative faktor er den aktuelle implementering divideret med den tilsvarende referenceimplementering:

| Implementering  | stream | Relativt mpath | Relativt tcp | Relativt quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### To-vejsforsinkelse

Enheden i tabellen er `µs`; jo lavere værdi, desto bedre:

| Implementering  | P50 | P95 | Relativt mpath P50 | Relativt mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Kommando til reproduktion:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Rådata: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Intern varm sti

Testtidspunkt: 2026-12-01; Apple M2 Max (12 kerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nul-kopiering og sidepulje

Enheden for forsinkelse i tabellen er `ns`, og enheden for gennemstrømning er `GiB/s`.

| Sti                    |   Forsinkelse |  Gennemstrømning |
| ----------------------- | -----: | ----: |
| GRO-delt nul-kopiering, 44 segmenter    |  187.2 | 302.0 |
| GRO-kopiering, 44 segmenter          | 1590.4 |  35.6 |
| Sidepulje, seal/open, 1380 B   |  183.6 |   7.0 |
| Heap-kopiering, seal/open, 1380 B |  179.3 |   7.2 |

GRO-gennemstrømningen beregnes ud fra antallet af bytes i skiverne eller kopieringerne og omfatter ikke efterfølgende protokolbehandling; både sidepulje- og heap-stierne omfatter én fuld seal/open.

#### Tidsbestemte hjul

Enheden for den samlede forbrugte tid i tabellen er `ns`; tiden pr. session beregnes ved at fordele den samlede tid ligeligt på antallet af sessioner.

| Antal sessioner |    Samlet forbrugt tid | Pr. session |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP og TCP

Enheden for forsinkelse i tabellen er `µs`, og enheden for gennemstrømning er `MiB/s`.

| Reference                 |  Forsinkelse |  Gennemstrømning |
| -------------------- | ----: | ----: |
| UDP, batchsendning og -modtagelse af 64×1380 | 352.0 | 239.3 |
| TCP, to-vejs rundtur over loopback, 1380 B  |  37.2 |  70.8 |

#### Testmetode

Den delte GRO-sti skærer kun superpakker i 44 segmenter, mens kopieringsstien kopierer det samme antal bytes; både sidepulje- og heap-stierne gennemfører én seal/open på 1380 bytes. I UDP-referencen sendes 64 datapakker på 1380 bytes i hver runde, og alle modtages igen; TCP-referencen gennemfører én to-vejs rundtur over en loopback-forbindelse; de tidsbestemte hjul udfører hver især en upsert og en udløbsgennemgang ved 1, 64, 1024 og 10000 sessioner.

#### Reproduktion

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
