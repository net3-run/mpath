Vietējā cilpas reālie mērījumi (3 ieviešanas × 2 scenāriju veidi): mpath kopējais rādītājs pret QUIC ir aptuveni 1,5 reizes (plūsmas caurlaidība 1,68 reizes, P50 RTT 1,38 reizes), bet pret TCP plūsmas caurlaidība ir 0,07 reizes un P50 RTT ir 1,45 reizes.

![mpath-hio gala uz galu plūsmas caurlaidības un RTT salīdzinājums ar konkurentiem](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Salīdzinājums ar konkurentiem

### Plūsmas caurlaidība

Tabulā izmantotā vienība ir `MiB/s`; jo lielāka vērtība, jo labāk:

| Ieviešana  | Plūsmas caurlaidība | Pret mpath | Pret QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Aizture abos virzienos

Tabulā izmantotā vienība ir `µs`; jo mazāka vērtība, jo labāk. Salīdzinājuma pret QUIC/TCP formāts ir `P50 attiecība / P95 attiecība`:

| Ieviešana  | P50 | P95 | Pret QUIC (P50/P95) | Pret TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Iekšējais karstais ceļš

Vienas iekārtas Criterion mikroetalons (Apple M2 Max (12 kodoli, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Nulles kopēšanas un lapu pūla karstais ceļš:

![mpath-hio nulles kopēšanas un atmiņas pūla karstā ceļa izpildes laiks](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Tabulā izmantotā vienība ir `ns/op`; jo mazāka, jo labāk:

| Ceļš                    |   Vidējā vērtība |
| ----------------------- | -----: |
| GRO koplietotā nulles kopēšana, 44 segmenti    |  187.2 |
| GRO kopēšana, 44 segmenti          | 1590.4 |
| Lapu pūla seal/open 1380 B   |  183.6 |
| Kaudzes kopēšana seal/open 1380 B |  179.3 |

UDP 64×1380 lielapjoma sūtīšana un saņemšana 352.0 µs (239.3 MiB/s), TCP cilpas RTT 37.2 µs; taimera rats katrai sesijai no 11.5 līdz 40.6 ns.

Pilnu sadalījumu skatiet raksta beigās sadaļā «Veiktspējas novērtējuma detaļas».
