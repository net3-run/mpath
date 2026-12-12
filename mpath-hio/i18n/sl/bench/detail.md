### Primerjava od konca do konca na lokalni napravi

Ocenjevalno okolje: Apple M2 Max (12 jeder, 64 GiB), macOS aarch64; pariteta `0x325c8c49406cb3d4`.

#### Pretok tokov

Enota v tabeli je `MiB/s`; večja vrednost je boljša. Relativni faktor je trenutna implementacija, deljena z ustrezno referenčno implementacijo:

| Implementacija  | stream | relativno do mpath | relativno do tcp | relativno do quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Čas odhoda in povratka

Enota v tabeli je `µs`; manjša vrednost je boljša:

| Implementacija  | P50 | P95 | relativno do mpath P50 | relativno do mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Naredki za ponovitev rezultatov:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Izvorni podatki: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Notranja hitra pot

Čas ocenjevanja: 2026-12-01; Apple M2 Max (12 jeder, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Brezkopiranje in zbirka strani

Enota zamude v tabeli je `ns`, enota pretoka pa `GiB/s`.

| Pot                    |   zamuda |  pretok |
| ----------------------- | -----: | ----: |
| Skupno brezkopiranje GRO, 44 segmentov    |  187.2 | 302.0 |
| Kopiranje GRO, 44 segmentov          | 1590.4 |  35.6 |
| Zbirka strani, seal/open, 1380 B   |  183.6 |   7.0 |
| Kopiranje iz gomile, seal/open, 1380 B |  179.3 |   7.2 |

Pretok GRO se izračuna glede na število bajtov v rezih ali kopijah, brez poznejše obdelave protokolov; poti zbirke strani in gomile vključujeta po eno celotno operacijo seal/open.

#### Časovna kolesa

Enota skupnega časa v tabeli je `ns`; čas na sejo je porazdeljen enakomerno med seje.

| Število sej |    skupni čas | na sejo |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP in TCP

Enota zamude v tabeli je `µs`, enota pretoka pa `MiB/s`.

| Referenca                 |  zamuda |  pretok |
| -------------------- | ----: | ----: |
| UDP, masovno pošiljanje in sprejemanje 64×1380 | 352.0 | 239.3 |
| TCP, povratni čas po zanki, 1380 B  |  37.2 |  70.8 |

#### Metoda ocenjevanja

Skupna pot GRO zareže le 44 segmentov prevelikih paketov, pot s kopiranjem pa kopira enako število bajtov; poti zbirke strani in gomile izvedeta po eno operacijo seal/open za 1380 bajtov. Referenca UDP v vsakem krogu pošlje 64 podatkovnih paketov po 1380 bajtov in jih vse sprejme; referenca TCP izvede eno potovanje v obe smeri po zankasti povezavi; časovna kolesa pa pri 1, 64, 1024 in 10000 sejah enkrat izvedejo upsert in pregled poteklih sej.

#### Ponovitev rezultatov

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
