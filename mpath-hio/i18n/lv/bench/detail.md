### Vietējā gala-gala salīdzinājums

Novērtējuma vide: Apple M2 Max (12 kodoli, 64 GiB), macOS aarch64; paritāte `0x325c8c49406cb3d4`.

#### Plūsmas caurlaides jauda

Tabulā izmantotā vienība ir `MiB/s`; jo lielāka vērtība, jo labāk. Relatīvais koeficients ir pašreizējās implementācijas vērtība, dalīta ar attiecīgās etalona implementācijas vērtību:

| Implementācija  | plūsma | relatīvi pret mpath | relatīvi pret tcp | relatīvi pret quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Divvirzienu aizture

Tabulā izmantotā vienība ir `µs`; jo mazāka vērtība, jo labāk:

| Implementācija  | P50 | P95 | relatīvi pret mpath P50 | relatīvi pret mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Atkārtošanas komanda:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Sākotnējie dati: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Iekšējais karstais ceļš

Novērtējuma laiks: 2026-12-01; Apple M2 Max (12 kodoli, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Nulles kopija un lapu pūlis

Tabulā aiztures vienība ir `ns`, caurlaides jaudas vienība — `GiB/s`.

| Ceļš                    |   aizture |  caurlaides jauda |
| ----------------------- | -----: | ----: |
| GRO koplietota nulles kopija, 44 segmenti    |  187.2 | 302.0 |
| GRO kopēšana, 44 segmenti          | 1590.4 |  35.6 |
| Lapu pūlis, seal/open 1380 B   |  183.6 |   7.0 |
| Kaudzes kopēšana, seal/open 1380 B |  179.3 |   7.2 |

GRO caurlaides jauda tiek aprēķināta pēc segmentēto vai nokopēto baitu skaita, neiekļaujot turpmāko protokola apstrādi; gan lapu pūļa, gan kaudzes ceļā tiek izpildīts viens pilns seal/open.

#### Laika ritens

Tabulā kopējā laika vienība ir `ns`; katras sesijas laiks tiek aprēķināts, sadalot kopējo laiku ar sesiju skaitu.

| Sesiju skaits |    kopējais laiks | uz sesiju |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP un TCP

Tabulā aiztures vienība ir `µs`, caurlaides jaudas vienība — `MiB/s`.

| Etalons                 |  aizture |  caurlaides jauda |
| -------------------- | ----: | ----: |
| UDP, 64×1380, masveida sūtīšana un saņemšana | 352.0 | 239.3 |
| TCP atgriešanas savienojums, divvirzienu ceļš, 1380 B  |  37.2 |  70.8 |

#### Novērtējuma metode

GRO koplietotajā ceļā tiek segmentēta tikai viena 44 segmentu pārsnieguma pakete, bet kopēšanas ceļā tiek nokopēts tāds pats baitu skaits; gan lapu pūļa, gan kaudzes ceļā tiek izpildīts viens 1380 baitu seal/open. UDP etalonā katrā ciklā tiek nosūtītas 64 pa 1380 baitiem lielas datagrammas un visas tiek saņemtas atpakaļ; TCP etalonā atgriešanas savienojumā tiek izpildīts viens divvirzienu ceļš; laika ritens tiek izpildīts ar 1, 64

#### Atveidošana

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
