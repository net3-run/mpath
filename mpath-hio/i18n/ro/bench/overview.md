Test de buclă locală (3 implementări × 2 tipuri de scenarii): mpath este de aproximativ 1,5 ori mai bun decât QUIC în ansamblu (debit de flux de 1,68 ori, P50 RTT de 1,38 ori), iar față de TCP debitul de flux este de 0,07 ori, P50 RTT fiind de 1,45 ori.

![Comparație end-to-end a debitului de flux și RTT pentru mpath-hio față de concurenți](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Comparație cu concurenții

### Debit de flux

Unitatea din tabel este `MiB/s`; cu cât valoarea este mai mare, cu atât mai bine:

| Implementare  | Debit de flux | Relativ la mpath | Relativ la QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latență dus-întors

Unitatea din tabel este `µs`; cu cât valoarea este mai mică, cu atât mai bine. Formatul relativ la QUIC/TCP este `raport P50 / raport P95`:

| Implementare  | P50 | P95 | Relativ la QUIC (P50/P95) | Relativ la TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Căi critice interne

Micro-benchmark Criterion pe o singură mașină (Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Căi critice zero-copy și pool de pagini:

![Timp de execuție pentru căile critice zero-copy și pool de memorie din mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Unitatea din tabel este `ns/op`; cu cât este mai mică, cu atât mai bine:

| Cale                    |   Medie |
| ----------------------- | -----: |
| GRO zero-copy partajat 44 de segmente    |  187.2 |
| GRO copiere 44 de segmente          | 1590.4 |
| Pool de pagini seal/open 1380 B   |  183.6 |
| Copiere pe heap seal/open 1380 B |  179.3 |

Trimitere și primire în lot UDP 64×1380 352.0 µs (239.3 MiB/s), RTT de buclă TCP 37.2 µs; roata de temporizare per sesiune 11.5 până la 40.6 ns.

Detaliile complete pe componente se găsesc în „Detalii privind evaluarea performanței” de la sfârșitul documentului.
