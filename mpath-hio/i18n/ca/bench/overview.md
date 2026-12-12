Proves en bucle local (3 implementacions × 2 tipus d'escenaris): mpath ofereix aproximadament 1,5 vegades més rendiment global que QUIC (rendiment del flux 1,68 vegades superior, P50 RTT 1,38 vegades superior), mentre que respecte de TCP el rendiment del flux és de 0,07 vegades i el P50 RTT és 1,45 vegades superior.

![Comparativa amb productes competidors del rendiment del flux i el RTT d'extrem a extrem de mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparativa amb productes competidors

### Rendiment del flux

La unitat de la taula és `MiB/s`; com més gran sigui el valor, millor:

| Implementació  | Rendiment del flux | Relatiu a mpath | Relatiu a QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latència d'anada i tornada

La unitat de la taula és `µs`; com més petit sigui el valor, millor. El format relatiu a QUIC/TCP és `relació P50 / relació P95`:

| Implementació  | P50 | P95 | Relatiu a QUIC (P50/P95) | Relatiu a TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Camins interns en calent

Microbenchmark Criterion en una sola màquina (Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Camins en calent de còpia zero i de reservori de pàgines:

![Temps dels camins en calent de còpia zero i de reservori de memòria de mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

La unitat de la taula és `ns/op`; com més petit sigui el valor, millor:

| Camí                    |   Mitjana |
| ----------------------- | -----: |
| Còpia zero compartida GRO, 44 segments    |  187.2 |
| Còpia GRO, 44 segments          | 1590.4 |
| Segellatge/obertura del reservori de pàgines, 1380 B   |  183.6 |
| Segellatge/obertura amb còpia del heap, 1380 B |  179.3 |

Enviament i recepció per lots UDP de 64×1380 en 352.0 µs (239.3 MiB/s); RTT en bucle TCP de 37.2 µs; cada sessió de la roda temporitzadora consumeix entre 11.5 i 40.6 ns.

Per veure el detall complet de cada partida, consulteu la secció «Detalls de l'avaluació de rendiment» al final del document.
