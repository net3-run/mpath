Lokal loopback-test (3 implementeringer × 2 scenarier): mpath er samlet ca. 1,5 gange bedre end QUIC (strømgennemstrømning 1,68 gange, P50 RTT 1,38 gange); i forhold til TCP er strømgennemstrømningen 0,07 gange, P50 RTT 1,45 gange.

![mpath-hio ende-til-ende strømgennemstrømning og RTT – sammenligning med konkurrenter](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Sammenligning med konkurrenter

### Strømgennemstrømning

Enheden i tabellen er `MiB/s`; jo højere, desto bedre:

| Implementering  | Strømgennemstrømning | Relativt til mpath | Relativt til QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Rundu-tid

Enheden i tabellen er `µs`; jo lavere, desto bedre. Formatet for relativt til QUIC/TCP er `P50-kvotient / P95-kvotient`:

| Implementering  | P50 | P95 | Relativt til QUIC (P50/P95) | Relativt til TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Intern varme sti

Enkeltmaskin Criterion mikrobenchmark (Apple M2 Max (12 kerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Varme stier for zero-copy og sidepulje:

![Tidsforbrug på varme stier for zero-copy og mindepulje i mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Enheden i tabellen er `ns/op`; jo lavere, desto bedre:

| Sti                    |   Gennemsnit |
| ----------------------- | -----: |
| GRO delt zero-copy, 44 segmenter    |  187.2 |
| GRO kopiering, 44 segmenter          | 1590.4 |
| Sidepulje seal/open 1380 B   |  183.6 |
| Heap-kopiering seal/open 1380 B |  179.3 |

UDP 64×1380 batch send/Modtag 352.0 µs (239.3 MiB/s), TCP loopback RTT 37.2 µs; tidsstyringshjul pr. session 11.5 til 40.6 ns.

Se »Detaljer om ydeevnevurdering« i slutningen af dokumentet for en komplet opdeling.
