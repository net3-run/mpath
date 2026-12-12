Testa rastîn a loopback-ê li ser makîneyê (3 pêkanîn × 2 cure senaryo): mpath li hember QUIC bi giştî nêzîkî 1.5 caran e (berdana herikînê 1.68 caran, P50 RTT 1.38 caran); li hember herikîna TCP, berdana herikînê 0.07 caran û P50 RTT 1.45 caran e.

![Berawirdkirina berdana herikînê û RTT-a dawiya-dawiya mpath-hio bi berhemên hevrik](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Berawirdkirina berhemên hevrik

### Berdana herikînê

Di tabloyê de yekeya pîvanê `MiB/s` e; nirxê bilindtir, baştir:

| Pêkanîn  | Berdana herikînê | Li gorî mpath | Li gorî QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Derengiya vegerê

Di tabloyê de yekeya pîvanê `µs` e; nirxê biçûktir, baştir. Formata li gorî QUIC/TCP: `P50 rêje / P95 rêje`:

| Pêkanîn  | P50 | P95 | Li gorî QUIC (P50/P95) | Li gorî TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Rêyên germ ên hundirîn

Benchmarka mîkro ya Criterion li ser yek makîneyê (Apple M2 Max (12 navok, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rêyên germ ên bê-kopya û depoya rûpelan:

![Demê xerckirî yê rêyên germ ên bê-kopya û depoya bîranînê ya mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Di tabloyê de yekeya pîvanê `ns/op` e; nirxê biçûktir, baştir:

| Rê                    |   Navîn |
| ----------------------- | -----: |
| GRO bê-kopya parvekirî 44 parçe    |  187.2 |
| GRO kopîkirî 44 parçe          | 1590.4 |
| Depoya rûpelan seal/open 1380 B   |  183.6 |
| Kopîkirina heapê seal/open 1380 B |  179.3 |

Wergirtin û şandina komî ya UDP bi 64×1380: 352.0 µs (239.3 MiB/s); RTT-a loopback-a TCP: 37.2 µs; her civîn ji bo çerxa demkî 11.5 heta 40.6 ns.

Ji bo hûrguliyên hemû beşan, li dawiya nivîsê «Hûrguliyên nirxandina performansê» bibînin.
