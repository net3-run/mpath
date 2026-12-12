Lokal loopback-test (3 implementasjonar × 2 scenarier): mpath gir samla om lag 1,5 gonger så mykje som QUIC (1,68 gonger straumgjennomstrøyming, 1,38 gonger P50 RTT), medan straumgjennomstrøyminga for TCP er 0,07 gonger og P50 RTT er 1,45 gonger.

![mpath-hio: Samanlikning av ende-til-ende-straumgjennomstrøyming og RTT med konkurrentar](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Samanlikning med konkurrentar

### Straumgjennomstrøyming

Eininga i tabellen er `MiB/s`; høgare verdiar er betre:

| Implementasjon  | Straumgjennomstrøyming | Relativt mpath | Relativt QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Rundturforsinking

Eininga i tabellen er `µs`; lågare verdiar er betre. Formatet relativt QUIC/TCP er `P50-forhold / P95-forhold`:

| Implementasjon  | P50 | P95 | Relativt QUIC (P50/P95) | Relativt TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Intern varmveg

Criterion-mikrobenchmark på éin maskin (Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Varmvegar for nullkopiering og sidepool:

![Tidsbruk i varmvegane for nullkopiering og minnepool i mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Eininga i tabellen er `ns/op`; lågare er betre:

| Varmveg                    |   Gjennomsnitt |
| ----------------------- | -----: |
| GRO-delt nullkopiering, 44 segment    |  187.2 |
| GRO-kopiering, 44 segment          | 1590.4 |
| Sidepool seal/open 1380 B   |  183.6 |
| Haugkopiering seal/open 1380 B |  179.3 |

UDP-batchsending og -mottak med 64×1380 tek 352.0 µs (239.3 MiB/s), TCP-loopback-RTT er 37.2 µs; tidsstyrt runde tek 11.5 til 40.6 ns per sesjon.

Sjå «Detaljert ytelsesvurdering» i slutten av dokumentet for alle delresultata.
