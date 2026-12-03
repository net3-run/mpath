Vrijeme testiranja: 2026-12-01; Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsiranje VT-a

Jedinica u tablici je `MiB/s`; veća vrijednost je bolja. Ulaz je u svim slučajevima jedan okvir zaslona 200×60.

| Opterećenje                              | Propusnost |
| --------------------------- | -----: |
| Ponovljeni SGR                           |     1039.1 |
| Samo ASCII                               |      700.3 |
| Miješani ANSI/UTF-8                      |      673.0 |
| Pomicanje zaslona                        |      507.5 |
| Samo CJK                                 |      315.8 |
| Miješani CJK                             |      206.3 |
| Miješani ANSI/UTF-8 (uz zadržanu snimku) |      662.9 |

### Razlike i renderiranje

Jedinica u tablici je `µs`; manja vrijednost je bolja.

| Operacija                                                 | Prosjek |
| ------------------------ | ----: |
| Kodiranje razlika                                         |   19.67 |
| Kodiranje razlika (upis u ponovno korišteni međuspremnik) |   19.90 |
| Puni ciklus razlika                                       |   51.40 |
| Dekodiranje razlika                                       |   30.39 |
| ANSI renderiranje                                         |   27.46 |
| Kodiranje razlika za jednu ćeliju                         |   0.419 |
| ANSI renderiranje jedne ćelije                            |   0.427 |
| Kodiranje razlika pri pomicanju                           |   1.383 |
| ANSI renderiranje pri pomicanju                           |   1.202 |

### Predviđanje i sinkronizacija stanja

U tablici je jedinica za predviđanje `ns`, a za ostale vrijednosti `µs`.

| Referentni test                                                  | Prosjek |
| ---------------------- | ----: |
| Predviđanje pritiska tipke                                       |    44.2 |
| Kodiranje razlika SSP rječnikom                                  |   47.91 |
| SSP ponovno sastavljanje fragmenata obrnutim redoslijedom, 280 B |   88.01 |

### Metodologija testiranja

Pri parsiranju VT-a ponavljano se unose unaprijed generirani okviri zaslona 200×60, obuhvaćajući samo ASCII, CJK, SGR i pomicanje zaslona; razlike i renderiranje mjere se zasebno na cijelom zaslonu i pri prepisivanju jedne ćelije; kod predviđanja mjere se jedno uvrštavanje pritiska tipke u red i lokalni prikaz; za SSP fragmente mjere se kompresija 40 okvira i ponovno sastavljanje 280 bajtova obrnutim redoslijedom.

### Reprodukcija

```sh
cargo bench -p bbb-term --bench term_hotpath
```
