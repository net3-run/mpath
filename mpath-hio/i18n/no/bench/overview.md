Lokal loopback-test (3 implementasjoner × 2 scenarier): mpath er omtrent 1,5 ganger så rask som QUIC samlet (strømthroughput 1,68 ganger, P50 RTT 1,38 ganger), mens for TCP er strømthroughput 0,07 ganger og P50 RTT er 1,45 ganger.

![mpath-hio: sammenligning av ende-til-ende-strømthroughput og RTT med konkurrenter](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Sammenligning med konkurrenter

### Strømthroughput

Enheten i tabellen er `MiB/s`; høyere verdier er bedre:

| Implementasjon  | Strømthroughput | Relativt mpath | Relativt QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Returdelay

Enheten i tabellen er `µs`; lavere verdier er bedre. Relativt QUIC/TCP angis som `P50-forhold / P95-forhold`:

| Implementasjon  | P50 | P95 | Relativt QUIC (P50/P95) | Relativt TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Intern varm sti

Mikrobenchmark med Criterion på én maskin (Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Varme stier for nullkopiering og sidepool:

![Tidsbruk for mpath-hios varme stier for nullkopiering og minnepool](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Enheten i tabellen er `ns/op`; lavere verdier er bedre:

| Sti                    |   Gjennomsnitt |
| ----------------------- | -----: |
| GRO delt nullkopiering, 44 segmenter    |  187,2 |
| GRO-kopiering, 44 segmenter          | 1590,4 |
| Sidepool seal/open, 1380 B   |  183,6 |
| Heap-kopiering seal/open, 1380 B |  179,3 |

UDP-bulkoverføring (64×1380) tok 352,0 µs (239,3 MiB/s); TCP-loopback-RTT var 37,2 µs; tidsstyrt hjul brukte 11,5–40,6 ns per økt.

Se «Ytelsesvurdering – detaljer» i slutten av dokumentet for fullstendige underpunkter.
