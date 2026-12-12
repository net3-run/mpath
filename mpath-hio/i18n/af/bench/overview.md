Lokalise terugsluitingsmeting (3 implementasies × 2 scenario's): mpath se algehele prestasie teen QUIC is ongeveer 1,5 keer (stroomdeurset 1,68 keer, P50 RTT 1,38 keer); teen TCP is stroomdeurset 0,07 keer en P50 RTT 1,45 keer.

![mpath-hio se end-to-end stroomdeurset en RTT-mededingingsvergelyking](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Mededingingsvergelyking

### Stroomdeurset

Eenheid in die tabel: `MiB/s`; hoe hoër die waarde, hoe beter:

| Implementering  | Stroomdeurset | Relatief tot mpath | Relatief tot QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Terugslagtyd

Eenheid in die tabel: `µs`; hoe laer die waarde, hoe beter. Relatief tot QUIC/TCP in die formaat `P50-verhouding / P95-verhouding`:

| Implementering  | P50 | P95 | Relatief tot QUIC (P50/P95) | Relatief tot TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interne warmroetes

Enkelmasjiene Criterion-mikrobensjien (Apple M2 Max (12 kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Warmroetes vir nul-kopies en bladsypoele:

![mpath-hio se tydverbruik op die warmroetes vir nul-kopies en geheuepoele](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Eenheid in die tabel: `ns/op`; hoe laer, hoe beter:

| Roete                    |   Gemiddeld |
| ----------------------- | -----: |
| GRO-gedeelde nul-kopies, 44 segmente    |  187.2 |
| GRO-kopies, 44 segmente          | 1590.4 |
| Bladsypoele seal/open, 1380 B   |  183.6 |
| Stoep-kopies seal/open, 1380 B |  179.3 |

UDP-bulkontvangs en -versending van 64×1380 pakke: 352,0 µs (239,3 MiB/s); TCP-terugsluitings-RTT: 37,2 µs; tydsbepaalde wiel: 11,5 tot 40,6 ns per sessie.

Vir die volledige uitsplitsing, sien "Prestasie-evaluasiedetaille" aan die einde van die dokument.
