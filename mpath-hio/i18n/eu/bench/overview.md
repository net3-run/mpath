Tokiko loopback proba errealak (3 inplementazio × 2 eszenatoki-tipo): mpath-ek QUIC-arekin alderatuta, guztizko errendimendua 1,5 aldiz inguru handiagoa da (fluxuaren bidezko transferentzia 1,68 aldiz, P50 RTT 1,38 aldiz); TCP-rekin alderatuta, berriz, fluxuaren bidezko transferentzia 0,07 aldikoa da eta P50 RTT 1,45 aldikoa.

![mpath-hio-ren muturretik muturrerako fluxuaren bidezko transferentziaren eta RTTaren lehiakideen arteko konparazioa](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Lehiakideen arteko konparazioa

### Fluxuaren bidezko transferentzia

Taulako unitatea `MiB/s` da; zenbaki handiagoa, hobe:

| Inplementazioa  | Fluxuaren bidezko transferentzia | mpath-arekin alderatuta | QUIC-rekin alderatuta |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Irteten-bideko atzerapena

Taulako unitatea `µs` da; zenbaki txikiagoa, hobe. QUIC/TCP-rekin alderatuta, formatua `P50 ratioa / P95 ratioa` da:

| Inplementazioa  | P50 | P95 | QUIC-rekin alderatuta (P50/P95) | TCP-rekin alderatuta (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Barruko bide beroa

Maquina bakarreko Criterion mikroproba (Apple M2 Max (12 nukleo, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Zero-kopia eta orri-basaren bide beroa:

![mpath-hio-ren zero-kopiaren eta memoria-basaren bide beroaren iraupena](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Taulako unitatea `ns/op` da; zenbaki txikiagoa, hobe:

| Bidea                    |   Batez bestekoa |
| ----------------------- | -----: |
| GRO partekatuko zero-kopia, 44 segmentu    |  187,2 |
| GRO kopiatua, 44 segmentu          | 1590,4 |
| Orri-basaren seal/open, 1380 B-tan   |  183,6 |
| Heap-eko kopia, seal/open, 1380 B-tan |  179,3 |

UDP bidez 64×1380 paketeen bidalketa eta jasotza multzoa: 352,0 µs (239,3 MiB/s); TCP loopback RTT: 37,2 µs; txandakatze-timer bakoitzeko saio bakoitzean: 11,5 eta 40,6 ns artean.

Atal bakoitzaren xehetasun osoak testuaren amaierako «Errendimendu-proben xehetasunak» atalean ikus daitezke.
