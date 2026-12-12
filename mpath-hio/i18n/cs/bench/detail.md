### Lokální srovnání end-to-end

Testovací prostředí: Apple M2 Max (12 jader, 64 GiB), macOS aarch64; parita `0x325c8c49406cb3d4`.

#### Propustnost toku

Jednotka v tabulce je `MiB/s`, vyšší hodnota je lepší. Relativní poměr je aktuální implementace dělená odpovídající referenční implementací:

| Implementace  | stream | relativně k mpath | relativně k tcp | relativně k quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Doba obousměrné odezvy

Jednotka v tabulce je `µs`, nižší hodnota je lepší:

| Implementace  | P50 | P95 | relativně k mpath P50 | relativně k mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Příkaz pro reprodukování:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Původní data: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interní kritická cesta

Čas testování: 2026-12-01; Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy a pool stránek

Jednotka odezvy v tabulce je `ns`, jednotka propustnosti je `GiB/s`.

| Cesta                    |   odezva |  propustnost |
| ----------------------- | -----: | ----: |
| Sdílené zero-copy GRO, 44 segmentů    |  187.2 | 302.0 |
| Kopírování GRO, 44 segmentů          | 1590.4 |  35.6 |
| Pool stránek seal/open 1380 B   |  183.6 |   7.0 |
| Kopírování z haldy seal/open 1380 B |  179.3 |   7.2 |

Propustnost GRO se počítá podle počtu bajtů rozdělených na řezy nebo zkopírovaných, bez následného zpracování protokolu; cesty poolu stránek i haldy zahrnují jeden úplný cyklus seal/open.

#### Časovací kolo

Jednotka celkové doby v tabulce je `ns`, doba na relaci se počítá jako průměr přes počet relací.

| Počet relací |    celková doba | na relaci |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP a TCP

Jednotka odezvy v tabulce je `µs`, jednotka propustnosti je `MiB/s`.

| Referenční test                 |  odezva |  propustnost |
| -------------------- | ----: | ----: |
| Hromadný příjem a odesílání UDP 64×1380 | 352.0 | 239.3 |
| Obousměrný přenos TCP přes loopback 1380 B  |  37.2 |  70.8 |

#### Metoda testování

Cesta sdíleného GRO řeže pouze nadbytečný paket na 44 segmentů, kopírovací cesta zkopíruje stejný počet bajtů; cesty poolu stránek i haldy absolvují jeden úplný cyklus seal/open o velikosti 1380 bajtů. Referenční test UDP v každém kole odešle 64 datagramů po 1380 bytech a všechny je znovu přijme; referenční test TCP provede jeden obousměrný přenos přes loopback spojení; časovací kolo provede jednou upsert a skenování expirací při 1, 64, 1024 a 10000 relacích.

#### Reprodukování

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
