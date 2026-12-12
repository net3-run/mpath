Test di loopback locale (3 implementazioni × 2 tipi di scenario): mpath supera QUIC di circa 1,5× in termini complessivi (throughput del flusso 1,68×, P50 RTT 1,38×); rispetto a TCP, il throughput del flusso è 0,07× e il P50 RTT è 1,45×.

![Confronto del throughput end-to-end e del RTT di mpath-hio con i concorrenti](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Confronto con i concorrenti

### Throughput del flusso

L'unità nella tabella è `MiB/s`; più alto è il valore, meglio è:

| Implementazione  | Throughput del flusso | Rispetto a mpath | Rispetto a QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Latenza di andata e ritorno

L'unità nella tabella è `µs`; più basso è il valore, meglio è. Il formato rispetto a QUIC/TCP è `rapporto P50 / rapporto P95`:

| Implementazione  | P50 | P95 | Rispetto a QUIC (P50/P95) | Rispetto a TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Percorsi caldi interni

Microbenchmark Criterion su singola macchina (Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Percorsi caldi per zero-copy e page pool:

![Tempi dei percorsi caldi zero-copy e memory pool di mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

L'unità nella tabella è `ns/op`; più basso è il valore, meglio è:

| Percorso                    |   Media |
| ----------------------- | -----: |
| GRO zero-copy condiviso, 44 segmenti    |  187.2 |
| GRO con copia, 44 segmenti          | 1590.4 |
| Page pool: seal/open, 1380 B   |  183.6 |
| Copia da heap: seal/open, 1380 B |  179.3 |

Invio/ricezione batch UDP 64×1380 in 352,0 µs (239,3 MiB/s); RTT di loopback TCP in 37,2 µs; timer wheel: da 11,5 a 40,6 ns per sessione.

Per il dettaglio completo dei singoli test, consultare la sezione «Dettagli della valutazione delle prestazioni» in fondo al documento.
