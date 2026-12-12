Lokálny test spätného obehu (3 implementácie × 2 typy scenárov): mpath dosahuje pri QUIC celkovo približne 1,5-násobok (prietok prúdu 1,68-násobok, P50 RTT 1,38-násobok), pri TCP prietok prúdu 0,07-násobok, P50 RTT 1,45-násobok.

![Porovnanie konkurenčných riešení prietoku prúdu a RTT v mpath-hio od konca ku koncu](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Porovnanie konkurenčných riešení

### Prietok prúdu

Jednotka v tabuľke je `MiB/s`, vyššia hodnota je lepšia:

| Implementácia  | Prietok prúdu | V pomere k mpath | V pomere ku QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latencia cesty tam a späť

Jednotka v tabuľke je `µs`, nižšia hodnota je lepšia. Formát v pomere ku QUIC/TCP je `P50 pomer / P95 pomer`:

| Implementácia  | P50 | P95 | V pomere ku QUIC (P50/P95) | V pomere ku TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interné horúce cesty

Mikrobenchmark Criterion na jednom stroji (Apple M2 Max (12 jadier, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Horúce cesty bezkopírovacieho prenosu a stránkového poľa:

![Časová náročnosť horúcich ciest bezkopírovacieho prenosu a pamäťového poľa v mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Jednotka v tabuľke je `ns/op`, nižšia hodnota je lepšia:

| Cesta                    |   Priemer |
| ----------------------- | -----: |
| Zdieľaný bezkopírovací prenos GRO, 44 segmentov    |  187,2 |
| Kopírovanie GRO, 44 segmentov          | 1590,4 |
| Stránkové pole, seal/open, 1380 B   |  183,6 |
| Kopírovanie z kopy, seal/open, 1380 B |  179,3 |

Hromadný odosielací a prijímací prenos UDP 64×1380: 352,0 µs (239,3 MiB/s), RTT spätného obehu TCP 37,2 µs; časovačová kolieska 11,5 až 40,6 ns na reláciu.

Úplné jednotlivé položky nájdete v časti „Podrobnosti hodnotenia výkonu" na konci dokumentu.
