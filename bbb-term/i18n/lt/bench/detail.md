Vertinimo data: 2026-12-01; Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### VT analizė

Lentelėje vienetai `MiB/s`; kuo didesnė reikšmė, tuo geriau. Įvestis visais atvejais – vienas 200×60 ekrano kadras.

| Apkrova                                      | Pralaidumas |
| --------------------------- | -----: |
| Kartojamas SGR                               |      1039.1 |
| Tik ASCII                                    |       700.3 |
| Mišrus ANSI/UTF-8                            |       673.0 |
| Slinkimo srautas                             |       507.5 |
| Tik CJK                                      |       315.8 |
| Mišrus CJK                                   |       206.3 |
| Mišrus ANSI/UTF-8 (laikoma momentinė kopija) |       662.9 |

### Skirtumai ir atvaizdavimas

Lentelėje vienetai `µs`; kuo mažiau, tuo geriau.

| Operacija                                                   | Vidurkis |
| ------------------------ | ----: |
| Skirtumų kodavimas                                          |    19.67 |
| Skirtumų kodavimas (rašoma į pakartotinai naudojamą buferį) |    19.90 |
| Skirtumų ciklas pirmyn ir atgal                             |    51.40 |
| Skirtumų dekodavimas                                        |    30.39 |
| ANSI atvaizdavimas                                          |    27.46 |
| Vienos ląstelės skirtumų kodavimas                          |    0.419 |
| Vienos ląstelės ANSI atvaizdavimas                          |    0.427 |
| Slinkimo skirtumų kodavimas                                 |    1.383 |
| Slinkimo ANSI atvaizdavimas                                 |    1.202 |

### Spėjimas ir būsenos sinchronizavimas

Lentelėje spėjimų vienetai `ns`, likę – `µs`.

| Testas                                             | Vidurkis |
| ---------------------- | ----: |
| Klavišo paspaudimo spėjimas                        |     44.2 |
| SSP žodyno skirtumų kodavimas                      |    47.91 |
| SSP fragmentų surinkimas atvirkštine tvarka, 280 B |    88.01 |

### Vertinimo metodika

VT analizėje pakartotinai tiekiami iš anksto sugeneruoti 200×60 kadrai, apimantys tik ASCII, CJK, SGR ir slinkimo srautą; skirtumai ir atvaizdavimas matuojami atskirai visame ekrane ir perrašant vieną ląstelę; spėjimuose matuojamas vieno klavišo paspaudimo įtraukimas į eilę ir vietinis atvaizdavimas; SSP fragmentuose matuojamas 40 kadrų suglaudinimas ir 280 baitų surinkimas atvirkštine tvarka.

### Atkartojimas

```sh
cargo bench -p bbb-term --bench term_hotpath
```
