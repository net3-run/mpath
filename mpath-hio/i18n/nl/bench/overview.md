Lokale loopback-metingen (3 implementaties × 2 scenario's): mpath scoort met QUIC in totaal circa 1,5× beter (streamdoorvoer 1,68×, P50 RTT 1,38×); met TCP een streamdoorvoer van 0,07× en een P50 RTT van 1,45×.

![mpath-hio: end-to-end streamdoorvoer en RTT – vergelijking met concurrenten](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Vergelijking met concurrenten

### Streamdoorvoer

Eenheid in de tabel: `MiB/s`; hoe hoger de waarde, hoe beter:

| Implementatie  | Streamdoorvoer | Relatief t.o.v. mpath | Relatief t.o.v. QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Round-tripvertraging

Eenheid in de tabel: `µs`; hoe lager de waarde, hoe beter. Notatie t.o.v. QUIC/TCP: `P50-verhouding / P95-verhouding`:

| Implementatie  | P50 | P95 | Relatief t.o.v. QUIC (P50/P95) | Relatief t.o.v. TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Interne hot paths

Microbenchmarks met Criterion op één machine (Apple M2 Max (12 cores, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Hot paths voor zero-copy en page pools:

![Tijdsduur van de zero-copy- en memory-pool-hot paths van mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Eenheid in de tabel: `ns/op`; hoe lager, hoe beter:

| Pad                    | Gemiddelde |
| ----------------------- | -----: |
| GRO gedeelde zero-copy, 44 segmenten | 187,2 |
| GRO-kopie, 44 segmenten | 1590,4 |
| Page pool seal/open, 1380 B | 183,6 |
| Heap-kopie seal/open, 1380 B | 179,3 |

UDP batchgewijs verzenden/ontvangen (64×1380): 352,0 µs (239,3 MiB/s); TCP-loopback-RTT: 37,2 µs; timer per sessie: 11,5 tot 40,6 ns.

Zie voor de volledige onderverdeling het gedeelte 'Prestatie-evaluatie – details' onderaan dit document.
