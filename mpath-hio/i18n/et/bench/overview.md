Kohaliku silmuse tegelik mõõtmine (3 rakendust × 2 stsenaariumit): mpath on QUIC-i suhtes tervikuna umbes 1,5 korda parem (voo läbilaskevõime 1,68 korda, P50 RTT 1,38 korda), TCP voo läbilaskevõime suhtes aga 0,07 korda ja P50 RTT 1,45 korda.

![mpath-hio otsast-otsani voo läbilaskevõime ja RTT konkurentidega võrdlus](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Konkurentidega võrdlus

### Voo läbilaskevõime

Tabelis on ühikuks `MiB/s`, mida suurem väärtus, seda parem:

| Rakendus | Voo läbilaskevõime | mpath suhtes | QUIC suhtes |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Edasi-tagasi viivitus

Tabelis on ühikuks `µs`, mida väiksem väärtus, seda parem. QUIC/TCP suhtes on vorming `P50 suhe / P95 suhe`:

| Rakendus | P50 | P95 | QUIC suhtes (P50/P95) | TCP suhtes (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Sisemine kuum tee

Ühe masina Criterioni mikromõõtmine (Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Nullkopeerimise ja leheküljepuhvri kuum tee:

![mpath-hio nullkopeerimise ja mälupooli kuum tee kulu](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Tabelis on ühikuks `ns/op`, mida väiksem, seda parem:

| Tee | Keskmine |
| ----------------------- | -----: |
| GRO jagatud nullkopeerimine, 44 segmenti | 187.2 |
| GRO kopeerimine, 44 segmenti | 1590.4 |
| Leheküljepooli seal/open 1380 B | 183.6 |
| Hunnikukopeerimine seal/open 1380 B | 179.3 |

UDP 64×1380 partii saatmine ja vastuvõtmine 352.0 µs (239.3 MiB/s), TCP silmuse RTT 37.2 µs; taimeriratta kulu sessiooni kohta 11.5 kuni 40.6 ns.

Täielik jaotus on artikli lõpus jaotises „Jõudluse hindamise üksikasjad”.
