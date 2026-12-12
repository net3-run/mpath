Testiranje lokalne petlje (3 implementacije × 2 scenarija): mpath u odnosu na QUIC daje ukupno oko 1,5× (protok struje 1,68×, P50 RTT 1,38×), a u odnosu na TCP protok struje iznosi 0,07×, a P50 RTT 1,45×.

![Usporedba konkurenta – end-to-end protok struje i RTT, mpath-hio](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Usporedba konkurenta

### Protok struje

Jedinica u tablici je `MiB/s`; što je veća vrijednost, to je bolje:

| Implementacija  | Protok struje | U odnosu na mpath | U odnosu na QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latencija (RTT)

Jedinica u tablici je `µs`; što je manja vrijednost, to je bolje. Format u odnosu na QUIC/TCP je `omjer P50 / omjer P95`:

| Implementacija  | P50 | P95 | U odnosu na QUIC (P50/P95) | U odnosu na TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interni vrući put

Mikrobenchmark Criterion na jednom stroju (Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Vrući puti za zero-copy i spremnik stranica:

![Vrijeme izvođenja vrućih putova za zero-copy i memorijski spremnik – mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Jedinica u tablici je `ns/op`; što je manje, to je bolje:

| Put                    |   Srednja vrijednost |
| ----------------------- | -----: |
| GRO zajednički zero-copy, 44 segmenta    |  187.2 |
| GRO kopiranje, 44 segmenta          | 1590.4 |
| seal/open u spremniku stranica, 1380 B   |  183.6 |
| seal/open kopiranjem iz hrpe, 1380 B |  179.3 |

UDP masovni prijenos i primanje 64×1380 traje 352.0 µs (239.3 MiB/s), TCP RTT u petlji 37.2 µs; vremenska kotačnica 11.5–40.6 ns po sesiji.

Potpune pojedinosti nalaze se u odjeljku „Detalji procjene performansi" na kraju teksta.
