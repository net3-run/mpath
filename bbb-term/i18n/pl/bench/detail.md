Czas pomiaru: 2026-12-01; Apple M2 Max (12-rdzeniowy, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Analiza VT

Jednostki w tabeli: `MiB/s`, im większe tym lepsze; wszystkie wejścia to jedna klatka ekranu 200×60.

| Obciążenie                                   | Przepustowość |
| --------------------------- | -----: |
| Powtarzane SGR                               |        1039.1 |
| Czysty ASCII                                 |         700.3 |
| Mieszany ANSI/UTF-8                          |         673.0 |
| Przewijanie ekranu                           |         507.5 |
| Czysty CJK                                   |         315.8 |
| Mieszany CJK                                 |         206.3 |
| Mieszany ANSI/UTF-8 (z trzymanym snapshotem) |         662.9 |

### Różnice i renderowanie

Jednostki w tabeli: `µs`, im mniejsze tym lepsze.

| Operacja                                              | Średnia |
| ------------------------ | ----: |
| Kodowanie różnic                                      |   19.67 |
| Kodowanie różnic (zapis do bufora ponownie używanego) |   19.90 |
| Różnica (obieg)                                       |   51.40 |
| Dekodowanie różnic                                    |   30.39 |
| Renderowanie ANSI                                     |   27.46 |
| Kodowanie różnicy – pojedyncza komórka                |   0.419 |
| Renderowanie ANSI – pojedyncza komórka                |   0.427 |
| Kodowanie różnicy – przewijanie                       |   1.383 |
| Renderowanie ANSI – przewijanie                       |   1.202 |

### Predykcja i synchronizacja stanu

Jednostka predykcji w tabeli: `ns`, pozostałe jednostki: `µs`.

| Referencja                                                  | Średnia |
| ---------------------- | ----: |
| Predykcja klawisza                                          |    44.2 |
| Kodowanie różnic słownika SSP                               |   47.91 |
| SSP – reasemblacja fragmentów w odwrotnej kolejności, 280 B |   88.01 |

### Metoda pomiaru

Analiza VT opiera się na wielokrotnym podawaniu wygenerowanych wcześniej klatek 200×60, obejmując czysty ASCII, CJK, SGR oraz przewijanie ekranu; różnice i renderowanie mierzono osobno dla pełnego ekranu i edycji pojedynczej komórki; predykcję mierzono dla jednego klawisza w kolejce i lokalnego echa; fragmenty SSP mierzono dla kompresji 40 klatek i reasemblacji 280 bajtów w odwrotnej kolejności.

### Reprodukcja

```sh
cargo bench -p bbb-term --bench term_hotpath
```
