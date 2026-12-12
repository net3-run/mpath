### Lokálne porovnanie end-to-end

Testovacie prostredie: Apple M2 Max (12 jadier, 64 GiB), macOS aarch64; parita `0x325c8c49406cb3d4`.

#### Prietok toku

Jednotka v tabuľke je `MiB/s`, vyššia hodnota je lepšia. Relatívny koeficient je súčasná implementácia delená príslušnou referenčnou implementáciou:

| Implementácia  | stream | relatívne k mpath | relatívne k tcp | relatívne k quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latencia cesty tam a späť

Jednotka v tabuľke je `µs`, nižšia hodnota je lepšia:

| Implementácia  | P50 | P95 | relatívne k mpath P50 | relatívne k mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Príkaz na reprodukovanie:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Pôvodné údaje: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Interná horúca cesta

Čas testovania: 2026-12-01; Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy a vyrovnávacia pamäť stránok

Jednotka latencie v tabuľke je `ns`, jednotka prietoku je `GiB/s`.

| Cesta                    |   Latencia |  Prietok |
| ----------------------- | -----: | ----: |
| Zdieľané zero-copy GRO, 44 segmentov    |  187.2 | 302.0 |
| Kopírovanie GRO, 44 segmentov          | 1590.4 |  35.6 |
| Vyrovnávacia pamäť stránok seal/open 1380 B   |  183.6 |   7.0 |
| Kopírovanie z hromady seal/open 1380 B |  179.3 |   7.2 |

Prietok GRO sa počíta podľa počtu bajtov v rezných prvkoch alebo skopírovaných údajoch, bez následného spracovania protokolu; cesty vyrovnávacej pamäte stránok aj hromady obsahujú jednu úplnú operáciu seal/open.

#### Časované koleso

Jednotka celkového času v tabuľke je `ns`; čas na reláciu sa priemeruje podľa počtu relácií.

| Počet relácií |    Celkový čas | Na reláciu |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP a TCP

Jednotka latencie v tabuľke je `µs`, jednotka prietoku je `MiB/s`.

| Referencia                 |  Latencia |  Prietok |
| -------------------- | ----: | ----: |
| Hromadné odosielanie/prijímanie UDP 64×1380 | 352.0 | 239.3 |
| Cesta tam a späť TCP s obehovou slučkou 1380 B  |  37.2 |  70.8 |

#### Metóda testovania

Cesta zdieľaného GRO rozreže iba 44 segmentov nadmerného paketu, cesta kopírovania skopíruje rovnaký počet bajtov; cesty vyrovnávacej pamäte stránok aj hromady vykonajú jednu operáciu seal/open s veľkosťou 1380 bajtov. Referencia UDP v každom kole odošle 64 datagramov s veľkosťou 1380 bajtov a všetky prijme; referencia TCP vykoná jednu cestu tam a späť cez obehovú slučku; časované koleso vykoná pri 1, 64, 1024 a 10000 reláciách po jednom upserte a skenovaní expirácie.

#### Reprodukovanie

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
