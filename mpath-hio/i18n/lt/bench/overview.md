Vietinio kilpinio testavimas (3 įgyvendinimai × 2 scenarijų tipai): mpath bendru atveju prieš QUIC pasiekė apie 1,5 karto geresnį rezultatą (srauto našumas – 1,68 karto, P50 RTT – 1,38 karto), prieš TCP srauto našumas – 0,07 karto, P50 RTT – 1,45 karto.

![mpath-hio galinių taškų srauto našumo ir RTT palyginimas su konkurentais](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## Palyginimas su konkurentais

### Srauto našumas

Lentelėje naudojamas vienetas – `MiB/s`; kuo didesnė vertė, tuo geriau:

| Įgyvendinimas  | Srauto našumas | Palyginus su mpath | Palyginus su QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Dviejų krypčių delsa

Lentelėje naudojamas vienetas – `µs`; kuo mažesnė vertė, tuo geriau. Palyginimas su QUIC/TCP pateikiamas formatu `P50 santykis / P95 santykis`:

| Įgyvendinimas  | P50 | P95 | Palyginus su QUIC (P50/P95) | Palyginus su TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Vidinis karštasis kelias

Vieno kompiuterio Criterion mikrobandomoji programa (Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Nulinio kopijavimo ir puslapių baseino karštieji keliai:

![mpath-hio nulinio kopijavimo ir atminties baseino karštųjų kelių trukmė](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Lentelėje naudojamas vienetas – `ns/op`; kuo mažesnė vertė, tuo geriau:

| Kelias                    |   Vidurkis |
| ----------------------- | -----: |
| GRO bendras nulinis kopijavimas, 44 segmentai    |  187.2 |
| GRO kopijavimas, 44 segmentai          | 1590.4 |
| Puslapių baseino seal/open, 1380 B   |  183.6 |
| Krūdos kopijavimas, seal/open, 1380 B |  179.3 |

UDP 64×1380 masinis siuntimas ir priėmimas – 352,0 µs (239,3 MiB/s), TCP kilpinis RTT – 37,2 µs; laikmačio ratas kiekvienai sesijai – nuo 11,5 iki 40,6 ns.

Visas išsamus suskaičiavimas pateiktas straipsnio pabaigoje esančiame skyriuje „Išsamus našumo vertinimas".
