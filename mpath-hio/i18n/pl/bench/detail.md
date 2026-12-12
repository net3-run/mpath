### Porównanie end-to-end na tej samej maszynie

Środowisko testowe: Apple M2 Max (12 rdzeni, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Przepływ strumienia

Jednostka w tabeli: `MiB/s` — im wyższa wartość, tym lepiej. Współczynnik względny to wynik bieżącej implementacji podzielony przez wynik odpowiadającej implementacji referencyjnej:

| Implementacja  | stream | względem mpath | względem tcp | względem quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Opóźnienie w obie strony

Jednostka w tabeli: `µs` — im niższa wartość, tym lepiej:

| Implementacja  | P50 | P95 | względem mpath P50 | względem mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Polecenie odtwarzania:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dane źródłowe: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Wewnętrzne gorące ścieżki

Czas testu: 2026-12-01; Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Zero-copy i pula stron

Jednostka opóźnienia w tabeli: `ns`, jednostka przepływu: `GiB/s`.

| Ścieżka                    |   Opóźnienie |  Przepływ |
| ----------------------- | -----: | ----: |
| Współdzielone zero-copy GRO, 44 segmenty    |  187.2 | 302.0 |
| Kopiowanie GRO, 44 segmenty          | 1590.4 |  35.6 |
| Pula stron, seal/open 1380 B   |  183.6 |   7.0 |
| Kopiowanie ze sterty, seal/open 1380 B |  179.3 |   7.2 |

Przepływ GRO obliczono na podstawie liczby bajtów w wycinkach lub kopiach, bez uwzględnienia późniejszego przetwarzania protokołu; ścieżki puli stron i sterty zawierają po jednym pełnym cyklu seal/open.

#### Koła czasowe

Całkowity czas w tabeli podano w jednostce `ns`; czas na sesję obliczono jako średnia z liczby sesji.

| Liczba sesji |    Całkowity czas | Na sesję |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP i TCP

Jednostka opóźnienia w tabeli: `µs`, jednostka przepływu: `MiB/s`.

| Test referencyjny                 |  Opóźnienie |  Przepływ |
| -------------------- | ----: | ----: |
| UDP, masowa wysyłka i odbiór 64×1380 B | 352.0 | 239.3 |
| TCP, jedna pętla w obie strony, 1380 B  |  37.2 |  70.8 |

#### Metody testowe

Współdzielona ścieżka GRO dzieli na wycinki tylko pakiety przekraczające 44 segmenty, a ścieżka kopiująca kopiuje tę samą liczbę bajtów; zarówno ścieżka puli stron, jak i ścieżka sterty wykonują po jednym cyklu seal/open dla 1380 bajtów. W teście referencyjnym UDP w każdej rundzie wysyłanych jest 64 datagramów po 1380 bajtów i wszystkie są odbierane; test referencyjny TCP wykonuje jedną pętlę w obie strony na połączeniu pętlowym; koła czasowe wykonują po jednym upsert i skanowaniu wygaśnięć przy 1, 64, 1024 i 10000 sesjach.

#### Odtwarzanie wyników

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
