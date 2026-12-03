Čas merjenja: 2026-12-01; Apple M2 Max (12 jedrov, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Razčlanjanje VT

Enote v tabeli `MiB/s`, večje je bolje; vhod je vedno en okvir zaslona 200×60.

| Obremenitev                            | Prepustnost |
| --------------------------- | -----: |
| Ponovljeni SGR                         |      1039.1 |
| Čisti ASCII                            |       700.3 |
| Mešano ANSI/UTF-8                      |       673.0 |
| Drsni preliv                           |       507.5 |
| Čisti CJK                              |       315.8 |
| Mešan CJK                              |       206.3 |
| Mešano ANSI/UTF-8 (z objemom posnetka) |       662.9 |

### Razlike in izris

Enote v tabeli `µs`, manjše je bolje.

| Operacija                                              | Povprečje |
| ------------------------ | ----: |
| Kodiranje razlik                                       |     19.67 |
| Kodiranje razlik (pisanje v ponovno izkoriščeni odboj) |     19.90 |
| Povratni obhod razlik                                  |     51.40 |
| Dekodiranje razlik                                     |     30.39 |
| ANSI izris                                             |     27.46 |
| Kodiranje razlik enodatke                              |     0.419 |
| ANSI izris enodatke                                    |     0.427 |
| Kodiranje drsnih razlik                                |     1.383 |
| Drzni ANSI izris                                       |     1.202 |

### Napovedovanje in sinhronizacija stanja

Napovedovalne enote v tabeli `ns`, ostale enote `µs`.

| Referenca                                               | Povprečje |
| ---------------------- | ----: |
| Napovedovanje tipkanja                                  |      44.2 |
| SSP dikcionarsko kodiranje razlik                       |     47.91 |
| SSP sestavljanje razcepov v obratnem vrstnem redu 280 B |     88.01 |

### Metoda merjenja

Razčlanjanje VT ponovno vnese predgenerirane okvire 200×60 in pokrije čist ASCII, CJK, SGR ter drsni preliv; razlike in izris se merita ločeno za celoten zaslon in za posamično pisavo v enodatko; napovedovanje meri postavitev enega tipka v vrsto in lokalni odmev; SSP razcepi merijo stiskanje 40 okvirjev in sestavljanje 280 bajtov v obratnem vrstnem redu.

### Reprodukcija

```sh
cargo bench -p bbb-term --bench term_hotpath
```
