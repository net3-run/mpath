Loĝa ringa testo (3 realigoj × 2 scenaroj): mpath estas entute ĉirkaŭ 1,5× kompare al QUIC (flua trapaso 1,68×, P50 RTT 1,38×), sed kompare al TCP la flua trapaso estas 0,07× kaj P50 RTT estas 1,45×.

![mpath-hio: fino-fina flua trapaso kaj RTT — konkurenca komparo](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Konkurenca komparo

### Flua trapaso

La unuo en la tabelo estas `MiB/s`; pli granda valoro = pli bona:

| Realigo  | Flua trapaso | Rilate al mpath | Rilate al QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Duvoja prokrasto

La unuo en la tabelo estas `µs`; pli malgranda valoro = pli bona. Formato rilate al QUIC/TCP: `P50-rilato / P95-rilato`:

| Realigo  | P50 | P95 | Rilate al QUIC (P50/P95) | Rilate al TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interna varmpado

Unumaŝina mikrobenchmarks per Criterion (Apple M2 Max (12 kernoj, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Varmpadoj de senkopia kaj paĝpool:

![mpath-hio: daŭro de la varmpadoj de senkopia kaj mempool](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

La unuo en la tabelo estas `ns/op`; pli malgranda valoro = pli bona:

| Pado                    |   Meznombro |
| ----------------------- | -----: |
| GRO komuna senkopia 44 segmentoj    |  187.2 |
| GRO kopio 44 segmentoj          | 1590.4 |
| Paĝpool seal/open 1380 B   |  183.6 |
| Stacka kopio seal/open 1380 B |  179.3 |

UDP 64×1380 grupiga send-ricevo: 352.0 µs (239.3 MiB/s); TCP-ringa RTT: 37.2 µs; tempiga rado: 11.5–40.6 ns por sesio.

Por la plena detala analizo vidu «Detaloj de la rendimentotesto» fine de la teksto.
