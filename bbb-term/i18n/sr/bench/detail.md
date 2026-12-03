Vreme evaluacije: 2026-12-01; Apple M2 Max (12 jezgri, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsiranje VT

Jedinice u tabeli `MiB/s`, veće je bolje; ulaz je uvek jedan okvir ekrana 200×60.

| Opterećenje                            | Propusnost |
| --------------------------- | -----: |
| Ponovljeni SGR                         |     1039.1 |
| Čisti ASCII                            |      700.3 |
| Mešoviti ANSI/UTF-8                    |      673.0 |
| Kotrljanje ekrana                      |      507.5 |
| Čisti CJK                              |      315.8 |
| Mešoviti CJK                           |      206.3 |
| Mešoviti ANSI/UTF-8 (uz zadržani snap) |      662.9 |

### Razlike i renderovanje

Jedinice u tabeli `µs`, manje je bolje.

| Operacija                                              | Prosek |
| ------------------------ | ----: |
| Kodiranje razlike                                      |  19.67 |
| Kodiranje razlike (pisanje u ponovo iskorišćeni bafer) |  19.90 |
| Razlika tamo-ova                                       |  51.40 |
| Dekodiranje razlike                                    |  30.39 |
| ANSI renderovanje                                      |  27.46 |
| Kodiranje razlike jedne ćelije                         |  0.419 |
| ANSI renderovanje jedne ćelije                         |  0.427 |
| Kodiranje razlike kotrljanja                           |  1.383 |
| ANSI renderovanje kotrljanja                           |  1.202 |

### Predikcija i sinhronizacija stanja

Jedinice predikcije u tabeli `ns`, ostale jedinice `µs`.

| Osnova                                       | Prosek |
| ---------------------- | ----: |
| Predikcija tiskanja tastera                  |   44.2 |
| SSP kodiranje razlike rečnika                |  47.91 |
| SSP inverzna rekonstrukcija fragmenata 280 B |  88.01 |

### Metoda evaluacije

Parsiranje VT ponovno upisuje unapred generisane okvire 200×60, pokrivajući čisti ASCII, CJK, SGR i kotrljanje ekrana; razlike i renderovanje mere se odvojeno na celom ekranu i na izmeni jedne ćelije; predikcija meri jedno učitavanje tastera u red i lokalni eho; SSP fragmentacija meri kompresiju 40 okvira i inverznu rekonstrukciju od 280 bajtova.

### Reprodukcija

```sh
cargo bench -p bbb-term --bench term_hotpath
```
