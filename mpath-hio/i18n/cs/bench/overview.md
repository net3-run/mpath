Místní test zpětné smyčky (3 implementace × 2 kategorie scénářů): mpath dosahuje u QUIC celkově cca 1,5násobku (průtok toku 1,68násobek, P50 RTT 1,38násobek), zatímco u toku TCP je průtok 0,07násobku a P50 RTT 1,45násobku.

![Srovnání konkurenčních řešení podle průtoku toku a RTT v koncovém bodě pro mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Srovnání konkurenčních řešení

### Průtok toku

Jednotka v tabulce je `MiB/s`; čím vyšší hodnota, tím lépe:

| Implementace  | Průtok toku | Relativně k mpath | Relativně k QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Doba oboustranného přenosu

Jednotka v tabulce je `µs`; čím nižší hodnota, tím lépe. Formát relativně k QUIC/TCP: `P50 poměr / P95 poměr`:

| Implementace  | P50 | P95 | Relativně k QUIC (P50/P95) | Relativně k TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interní hot path

Mikrobenchmark Criterion na jednom stroji (Apple M2 Max (12 jader, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Hot path pro zero-copy a stránkový pool:

![Doba trvání hot path pro zero-copy a paměťový pool v mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Jednotka v tabulce je `ns/op`; čím nižší hodnota, tím lépe:

| Cesta                    |   Průměr |
| ----------------------- | -----: |
| Sdílený zero-copy GRO, 44 segmentů    |  187,2 |
| Kopírování GRO, 44 segmentů          | 1590,4 |
| seal/open stránkového poolu, 1380 B   |  183,6 |
| seal/open kopie z haldy, 1380 B       |  179,3 |

Hromadný příjem a odesílání UDP, 64×1380: 352,0 µs (239,3 MiB/s); RTT zpětné smyčky TCP: 37,2 µs; časování kola: 11,5 až 40,6 ns na relaci.

Úplný rozpis jednotlivých položek najdete na konci dokumentu v části „Podrobnosti hodnocení výkonu“.
