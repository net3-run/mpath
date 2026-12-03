Czas testu: 2026-12-01; Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Opóźnienia warstwy danych

Jednostki w tabeli: `ns`; im mniej, tym lepiej; pętla zwrotna 1k pakietów rozliczana per pakiet.

| Benchmark                                          |     Średnia |
| ------------------------ | ----------: |
| Kodowanie/dekodowanie nagłówka ramki danych        |        60.8 |
| Kodowanie/dekodowanie ramki ACK                    |       104.0 |
| Pętla zwrotna 1k pakietów (per pakiet)             |     1 067,6 |
| Reasemblacja 1 MiB, 4 ścieżki, zakłócona kolejność |   139 725,3 |
| 4 ścieżki, 5% utraty, odzysk SACK                  | 1 610 945,6 |

### Przepustowość warstwy danych

Jednostki w tabeli: `GiB/s`; im więcej, tym lepiej.

| Benchmark                                          | Przepustowość |
| ------------------------ | ----: |
| Kodowanie/dekodowanie nagłówka ramki danych        |         19,93 |
| Reasemblacja 1 MiB, 4 ścieżki, zakłócona kolejność |          6,99 |
| 4 ścieżki, 5% utraty, odzysk SACK                  |          0,75 |

Pętla zwrotna 1k pakietów: 0,94 Mpps.

### Metoda testowania

Każdy benchmark jest niezależnie rozgrzewany przez 3 s, a następnie pobiera się 100 próbek i oblicza średnią. Kodowanie/dekodowanie nagłówka ramki i ACK używa obciążenia 1300 bajtów; odzysk 4 ścieżek przy stałej 5% utracie pakietów i łącznej wielkości 1,3 MB; reasemblacja zakłóconej kolejności używa wiadomości 1 MiB, przy czym każdy blok dociera w zakłóconej kolejności.

### Reprodukowalność

```sh
cargo bench -p mpath-core --bench core_hotpath
```
