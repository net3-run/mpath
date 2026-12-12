Mätning av lokal loopback (3 implementeringar × 2 scenarier): mpath ger sammanlagt cirka 1,5 gånger bättre prestanda än QUIC (flödesgenomströmning 1,68 gånger, P50 RTT 1,38 gånger), medan flödesgenomströmningen för TCP är 0,07 gånger och P50 RTT är 1,45 gånger.

![Jämförelse av mpath-hios end-to-end-flödesgenomströmning och RTT med konkurrenter](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Jämförelse med konkurrenter

### Flödesgenomströmning

Enheten i tabellen är `MiB/s`; ju högre värde, desto bättre:

| Implementering  | Flödesgenomströmning | Relativt mpath | Relativt QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Returvägsfördröjning

Enheten i tabellen är `µs`; ju lägre värde, desto bättre. Format för relativt QUIC/TCP: `P50-förhållande / P95-förhållande`:

| Implementering  | P50 | P95 | Relativt QUIC (P50/P95) | Relativt TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Intern het väg

Inbyggd mikrobenchmark med Criterion (Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Het väg för nollkopiering och sidpuff:

![Tidsåtgång för mpath-hios heta vägar för nollkopiering och minnespuff](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Enheten i tabellen är `ns/op`; ju lägre värde, desto bättre:

| Väg                    |   Medelvärde |
| ----------------------- | -----: |
| GRO delad nollkopiering, 44 segment    |  187,2 |
| GRO kopiering, 44 segment          | 1590,4 |
| Sidpuff, seal/open 1380 B   |  183,6 |
| Heapkopiering, seal/open 1380 B |  179,3 |

UDP-bulköverföring med 64×1380 paket tar 352,0 µs (239,3 MiB/s), TCP-loopback-RTT är 37,2 µs; tidsstyrningshjulet tar 11,5–40,6 ns per session.

För fullständig detaljerad information, se "Detaljerad prestandautvärdering" i slutet av dokumentet.
