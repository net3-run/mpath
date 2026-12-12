### Samanlikning lokalt frå ende til ende

Testmiljø: Apple M2 Max (12 kjernar, 64 GiB), macOS aarch64; paritet `0x325c8c49406cb3d4`.

#### Straumgjennomstrøyming

Eininga i tabellen er `MiB/s`; høgare verdiar er betre. Den relative faktoren er den noverande implementasjonen dividert på den tilhøyrande referanseimplementasjonen:

| Implementasjon  | stream | relativt mpath | relativt tcp | relativt quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Rundreistforsinking

Eininga i tabellen er `µs`; lågare verdiar er betre:

| Implementasjon  | P50 | P95 | relativt mpath P50 | relativt mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Kommando for reprodusering:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Rådata: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Intern varmveg

Testtidspunkt: 2026-12-01; Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nullkopiering og sidepulje

Forsinkinga i tabellen er i `ns`, gjennomstrøyminga er i `GiB/s`.

| Veg                    |   Forsinking |  Gjennomstrøyming |
| ----------------------- | -----: | ----: |
| GRO delt nullkopiering, 44 segment    |  187.2 | 302.0 |
| GRO kopiering, 44 segment          | 1590.4 |  35.6 |
| Sidepulje seal/open, 1380 B   |  183.6 |   7.0 |
| Haugekopiering seal/open, 1380 B |  179.3 |   7.2 |

GRO-gjennomstrøyminga er rekna ut frå talet på byte som blir skiveinndelte eller kopierte, utan medrekna sein protokollhandsaming; både sidepulje- og haugvegane omfattar éi fullstendig seal/open-operasjon.

#### Tidsstyrt hjul

Samla tidsbruk i tabellen er i `ns`; tidsbruken per sesong er fordelt likt over talet på sesongar.

| Tal sesongar |    Samla tidsbruk | Per sesong |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP og TCP

Forsinkinga i tabellen er i `µs`, gjennomstrøyminga er i `MiB/s`.

| Referanse                 |  Forsinking |  Gjennomstrøyming |
| -------------------- | ----: | ----: |
| UDP 64×1380 batch send/mottak | 352.0 | 239.3 |
| TCP rundreise over loopback, 1380 B  |  37.2 |  70.8 |

#### Testmetode

Den delte GRO-vegen skiver berre eit superpakett i 44 segment, medan kopieringsvegen kopierer det same talet på byte; både sidepulje- og haugvegane utfører éi fullstendig seal/open-operasjon på 1380 byte. I UDP-referansen blir det i kvar runde sendt 64 datapakettar på 1380 byte, og alle blir tekne imot; TCP-referansen utfører éi rundreise over ein loopback-tilkopling; den tidsstyrte hjulet utfører éin upsert og éin utløpskontroll ved høvesvis 1, 64, 1024 og 10000 sesongar.

#### Reprodusering

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
