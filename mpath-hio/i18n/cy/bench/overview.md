Mesuriad dolen-leol ar y peiriant hwn (3 gweithrediad × 2 fath o senario): mae mpath tua 1.5 gwaith yn well na QUIC ar y cyfan (llif-drechter 1.68 gwaith, P50 RTT 1.38 gwaith), tra ar gyfer TCP mae'r llif-drechter yn 0.07 gwaith a'r P50 RTT yn 1.45 gwaith.

![Cymhariaeth mpath-hio â chynhyrchion cystadleuol ar lif-drechter a RTT pen-i-ben](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Cymhariaeth â chynhyrchion cystadleuol

### Llif-drechter

Mae unedau'r tabl yn `MiB/s`; po fwyaf yw'r gwerth, y gorau yw hi:

| Gweithrediad  | Llif-drechter | Cymharol â mpath | Cymharol â QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Oedi rownd-daith

Mae unedau'r tabl yn `µs`; po leiaf yw'r gwerth, y gorau yw hi. Y fformat ar gyfer cymharu â QUIC/TCP yw `cymhareb P50 / cymhareb P95`:

| Gweithrediad  | P50 | P95 | Cymharol â QUIC (P50/P95) | Cymharol â TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Llwybrau poeth mewnol

Micro-fecini prawf Criterion ar un peiriant (Apple M2 Max (12 craidd, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Llwybrau poeth sero-gopi a phwll tudalennau:

![Amser llwybrau poeth sero-gopi a phwll cof mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Mae unedau'r tabl yn `ns/op`; po leiaf yw'r gwerth, y gorau yw hi:

| Llwybr                    |   Cyfartaledd |
| ----------------------- | -----: |
| GRO sero-gopi a rennir 44 segment    |  187.2 |
| GRO copïo 44 segment          | 1590.4 |
| Pwll tudalennau seal/open 1380 B   |  183.6 |
| Copïo pentwr seal/open 1380 B |  179.3 |

Anfon a derbyn swmp UDP 64×1380 mewn 352.0 µs (239.3 MiB/s), RTT dolen-leol TCP yn 37.2 µs; olwyn amseru 11.5 i 40.6 ns fesul sesiwn.

Gwelir yr holl fanylion yn 「Manylion gwerthuso perfformiad」 ar ddiwedd y ddogfen.
