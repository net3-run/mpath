Matje reale në loopback-in lokal (3 implementime × 2 lloje skenarësh): mpath ndaj QUIC është përgjithësisht rreth 1.5 herë (rrjedha e transmetimit 1.68 herë, P50 RTT 1.38 herë), ndërsa ndaj TCP rrjedha e transmetimit është 0.07 herë dhe P50 RTT është 1.45 herë.

![Krahasimi i rrjedhës së transmetimit skaj-me-skaj dhe RTT-së së mpath-hio me konkurrentët](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Krahasimi me konkurrentët

### Rrjedha e transmetimit

Njësia në tabelë është `MiB/s`; sa më i madh numri, aq më mirë:

| Implementimi  | Rrjedha e transmetimit | Krahasuar me mpath | Krahasuar me QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Vonesa e udhëtimit vajtje-ardhje

Njësia në tabelë është `µs`; sa më i vogël numri, aq më mirë. Formati krahasues me QUIC/TCP është `raporti P50 / raporti P95`:

| Implementimi  | P50 | P95 | Krahasuar me QUIC (P50/P95) | Krahasuar me TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Rruga e nxehtë e brendshme

Mikrobenchmark Criterion në një makinë të vetme (Apple M2 Max (12 bërthama, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Rrugët e nxehta të zero-copy-t dhe të pishinës së faqeve:

![Koha e shpenzuar në rrugët e nxehta të zero-copy-t dhe të pishinës së memories për mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Njësia në tabelë është `ns/op`; sa më e vogël, aq më mirë:

| Rruga                    |   Mesatarja |
| ----------------------- | -----: |
| GRO zero-copy e përbashkët, 44 segmente    |  187.2 |
| GRO kopjim, 44 segmente          | 1590.4 |
| Pishina e faqeve seal/open 1380 B   |  183.6 |
| Kopjim nga heap-i, seal/open 1380 B |  179.3 |

Transmetimi dhe marrja në grup me UDP 64×1380 zgjat 352.0 µs (239.3 MiB/s), RTT-ja e loopback-ut me TCP 37.2 µs; rrota e kohëmatësit për çdo sesion 11.5 deri në 40.6 ns.

Zërat e plotë shihini në fund të dokumentit te «Detajet e vlerësimit të performancës».
