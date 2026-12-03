Jednomaszynowy mikrobenchmark Criterion (Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Przepustowość płaszczyzny danych:

![Przepustowość gorącej ścieżki płaszczyzny danych w mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

W tabeli użyto jednostki `GiB/s`; im większa wartość, tym lepiej:

| Obciążenie                                                    | Przepustowość |
| ------------------------ | ----: |
| Kodowanie i dekodowanie nagłówka ramki danych                 |         19.93 |
| Reasemblacja 1 MiB z 4 ścieżek przy odbiorze poza kolejnością |          6.99 |
| Odzyskiwanie SACK przy 5% utraty pakietów na 4 ścieżkach      |          0.75 |

Pojedyncza operacja: kodowanie i dekodowanie nagłówka ramki — 60.8 ns, kodowanie i dekodowanie ACK — 104.0 ns; pętla zwrotna dla 1k pakietów — 1.07 ms (1.07 µs/pakiet).
