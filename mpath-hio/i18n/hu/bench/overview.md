Helyi visszahurok-mérés (3 megvalósítás × 2 forgatókönyv): az mpath a QUIChez képest összesített ~1,5-szörös (folyamátvitel 1,68-szor, P50 RTT 1,38-szor); TCP folyamátvitel 0,07-szer, P50 RTT 1,45-szer.

![mpath-hio végpontok közötti folyamátvitel és RTT versenytársakkal való összehasonlítása](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Versenytársakkal való összehasonlítás

### Folyamátvitel

A táblázat egysége `MiB/s`; minél nagyobb az érték, annál jobb:

| Megvalósítás  | Folyamátvitel | Az mpathhez képest | A QUIChez képest |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Menetidő

A táblázat egysége `µs`; minél kisebb az érték, annál jobb. A QUIChez/TCPhöz viszonyított formátum: `P50 arány / P95 arány`:

| Megvalósítás  | P50 | P95 | A QUIChez képest (P50/P95) | A TCVhez képest (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Belső forró útvonalak

Egygépes Criterion mikrobenchmark (Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Zero-copy és oldaltároló-pool forró útvonalai:

![mpath-hio zero-copy és memóriapool forró útvonalainak időigénye](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

A táblázat egysége `ns/op`; minél kisebb, annál jobb:

| Útvonal                    |   Átlagérték |
| ----------------------- | -----: |
| GRO megosztott zero-copy, 44 szegmens    |  187.2 |
| GRO másolás, 44 szegmens          | 1590.4 |
| Oldaltároló-pool seal/open, 1380 B   |  183.6 |
| Halom-másolás seal/open, 1380 B |  179.3 |

UDP 64×1380 tömeges küldés-fogadás: 352.0 µs (239.3 MiB/s); TCP visszahurok-RTT: 37.2 µs; az időzített kör munkamenetenként 11,5 és 40,6 ns.

A teljes részletekért lásd a dokumentum végén a „Teljesítményértékelés részletei" részt.
