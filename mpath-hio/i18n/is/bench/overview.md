Staðbundin hringrásprófun (3 útfærslur × 2 gerðir): mpath er um það bil 1,5-föld heildarvers QUIC (flæðisþyrping 1,68-föld, P50 RTT 1,38-föld), en vers TCP er flæðisþyrpingin 0,07-föld og P50 RTT 1,45-föld.

![Samanburður mpath-hio: end-til-end-flæðisþyrping og RTT við samkeppnislausnir](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Samanburður við samkeppnislausnir

### Flæðisþyrping

Eining í töflunni: `MiB/s`; því hærri tölunni, því betra:

| Útfærsla  | Flæðisþyrping | Miðað við mpath | Miðað við QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Tvívegna tafir

Eining í töflunni: `µs`; því lægri tölunni, því betra. Formið fyrir miðað við QUIC/TCP er `P50-hlutfall / P95-hlutfall`:

| Útfærsla  | P50 | P95 | Miðað við QUIC (P50/P95) | Miðað við TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Innri heitu leiðir

Smáviðmiðun með Criterion á einni véli (Apple M2 Max (12 kjarna, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Heitu leiðir fyrir nollafritun og síðubúfa:

![Tímafrekni heitu leiðanna fyrir nollafritun og minnisbúfa í mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Eining í töflunni: `ns/op`; því lægri, því betra:

| Leið                    |   Meðaltal |
| ----------------------- | -----: |
| Samdeild nollafritun með GRO, 44 snið    |  187.2 |
| Afritun með GRO, 44 snið          | 1590.4 |
| Síðubúfi seal/open, 1380 B   |  183.6 |
| Afritun úr steypi, seal/open, 1380 B |  179.3 |

UDP-sending/mótun í hópum, 64×1380, tekur 352.0 µs (239.3 MiB/s); RTT í TCP-hringrás 37.2 µs; tímakallhringrás 11.5–40.6 ns fyrir hvert samtal.

Fjölþætt greinarmat frammistöðumat má finna í „Nánari frammistöðumat" í lok textans.
