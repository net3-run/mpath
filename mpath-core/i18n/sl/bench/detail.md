Čas merjenja: 2026-12-01; Apple M2 Max (12 jeder, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Zakasnitev podatkovne ravnine

Enote v tabeli so `ns`, manjše vrednosti so boljše; pri povratni zanki 1k paketov je vrednost obračunana na paket.

| Preskus                                                                  |   Povprečje |
| ------------------------ | ----------: |
| Kodiranje in dekodiranje glave podatkovnega okvirja                      |        60.8 |
| Kodiranje in dekodiranje okvirja ACK                                     |       104.0 |
| Oddaja in sprejem v povratni zanki 1k paketov (na paket)                 |     1,067.6 |
| Štiripotno ponovno sestavljanje 1 MiB podatkov, prejetih izven zaporedja |   139,725.3 |
| Okrevanje s SACK pri 4 poteh in 5 % izgubi paketov                       | 1,610,945.6 |

### Prepustnost podatkovne ravnine

Enote v tabeli so `GiB/s`, večje vrednosti so boljše.

| Preskus                                                                  | Prepustnost |
| ------------------------ | ----: |
| Kodiranje in dekodiranje glave podatkovnega okvirja                      |       19.93 |
| Štiripotno ponovno sestavljanje 1 MiB podatkov, prejetih izven zaporedja |        6.99 |
| Okrevanje s SACK pri 4 poteh in 5 % izgubi paketov                       |        0.75 |

Povratna zanka 1k paketov doseže 0.94 Mpps.

### Metoda merjenja

Za vsak preskus se izvede ločeno 3-sekundno ogrevanje, nato se zabere 100 vzorcev in izračuna povprečje. Pri kodiranju in dekodiranju glave okvirja ter ACK se uporabi 1300-bajtna koristna obremenitev; pri okrevanju na štirih poteh sta izguba paketov fiksno nastavljena na 5% in skupna količina na 1.3 MB; pri ponovnem sestavljanju izven zaporedja se uporabi sporočilo velikosti 1 MiB, vsak blok pa prispe izven zaporedja.

### Ponovljivost

```sh
cargo bench -p mpath-core --bench core_hotpath
```
