Data evaluării: 2026-12-01; Apple M2 Max (12 nuclee, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Parsare VT

Unitatea de măsură din tabel este `MiB/s`; cu cât valoarea este mai mare, cu atât mai bine. Toate intrările reprezintă câte un cadru al unui ecran de 200×60.

| Sarcină                                  |  Debit |
| --------------------------- | -----: |
| SGR repetat                              | 1039.1 |
| ASCII pur                                |  700.3 |
| ANSI/UTF-8 mixt                          |  673.0 |
| Derulare continuă a ecranului            |  507.5 |
| CJK pur                                  |  315.8 |
| CJK mixt                                 |  206.3 |
| ANSI/UTF-8 mixt (cu instantaneu reținut) |  662.9 |

### Diferențe și randare

Unitatea de măsură din tabel este `µs`; cu cât valoarea este mai mică, cu atât mai bine.

| Operație                                                     | Medie |
| ------------------------ | ----: |
| Codificarea diferențelor                                     | 19.67 |
| Codificarea diferențelor (scriere într-un buffer reutilizat) | 19.90 |
| Codificare și decodificare a diferențelor                    | 51.40 |
| Decodificarea diferențelor                                   | 30.39 |
| Randare ANSI                                                 | 27.46 |
| Codificarea diferențelor pentru o singură celulă             | 0.419 |
| Randare ANSI pentru o singură celulă                         | 0.427 |
| Codificarea diferențelor la derulare                         | 1.383 |
| Randare ANSI la derulare                                     | 1.202 |

### Predicție și sincronizarea stării

În tabel, unitatea de măsură pentru predicție este `ns`, iar pentru celelalte valori este `µs`.

| Test de referință                                        | Medie |
| ---------------------- | ----: |
| Predicția apăsării tastelor                              |  44.2 |
| Codificarea diferențelor pentru dicționarul SSP          | 47.91 |
| Reasamblarea fragmentelor SSP sosite în dezordine, 280 B | 88.01 |

### Metodologia evaluării

Parsarea VT a fost testată prin alimentarea repetată cu cadre de 200×60 pregenerate, acoperind ASCII pur, CJK, SGR și derularea continuă a ecranului; diferențele și randarea au fost măsurate separat pentru ecranul complet și pentru modificarea unei singure celule; predicția a măsurat introducerea în coadă a unei apăsări de tastă și ecoul local; fragmentarea SSP a măsurat comprimarea a 40 de cadre și reasamblarea a 280 de octeți sosiți în dezordine.

### Reproducerea rezultatelor

```sh
cargo bench -p bbb-term --bench term_hotpath
```
