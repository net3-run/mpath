### Comparație end-to-end locală

Mediu de evaluare: Apple M2 Max (12 nuclee, 64 GiB), macOS aarch64; paritate `0x325c8c49406cb3d4`.

#### Debit de flux

Unitatea din tabel este `MiB/s`; cu cât valoarea este mai mare, cu atât mai bine. Raportul relativ reprezintă implementarea curentă împărțită la implementarea de referință corespunzătoare:

| Implementare  | stream | relativ față de mpath | relativ față de tcp | relativ față de quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Latență dus-întors

Unitatea din tabel este `µs`; cu cât valoarea este mai mică, cu atât mai bine:

| Implementare  | P50 | P95 | relativ față de mpath P50 | relativ față de mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Comandă pentru reproducere:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Date brute: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Căi interne rapide

Data evaluării: 2026-12-01; Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy și pool de pagini

Unitatea de latență din tabel este `ns`, iar unitatea de debit este `GiB/s`.

| Cale                    |   Latență |  Debit |
| ----------------------- | -----: | ----: |
| GRO partajat zero-copy, 44 de segmente    |  187.2 | 302.0 |
| GRO copiere, 44 de segmente          | 1590.4 |  35.6 |
| Pool de pagini seal/open, 1380 B   |  183.6 |   7.0 |
| Copiere pe heap, seal/open, 1380 B |  179.3 |   7.2 |

Debitul GRO se calculează pe baza numărului de octeți segmentați sau copiați, fără a include procesarea ulterioară la nivel de protocol; atât calea cu pool de pagini, cât și cea cu heap includ o operație completă seal/open.

#### Rote periodice

Unitatea pentru timpul total din tabel este `ns`; timpul per sesiune este mediat pe numărul de sesiuni.

| Număr de sesiuni |    Timp total | Per sesiune |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP și TCP

Unitatea de latență din tabel este `µs`, iar unitatea de debit este `MiB/s`.

| Referință                 |  Latență |  Debit |
| -------------------- | ----: | ----: |
| UDP, 64×1380, transmitere și recepție în lot | 352.0 | 239.3 |
| TCP, dus-întors pe buclă locală, 1380 B  |  37.2 |  70.8 |

#### Metodă de evaluare

Calea partajată GRO segmentează doar super-pachete de 44 de segmente, în timp ce calea de copiere copiază același număr de octeți; atât calea cu pool de pagini, cât și cea cu heap finalizează o operație seal/open de 1380 de octeți. Pentru referința UDP, fiecare rundă trimite 64 de datagrame de 1380 de octeți și le primește pe toate; referința TCP finalizează un dus-întors pe o conexiune în buclă locală; rota periodică execută câte o operație upsert și o scanare a expirării la 1, 64, 1024 și 10000 de sesiuni.

#### Reproducere

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
