### Pętla lokalna

Pętla lokalna nie ma opóźnień sieciowych ani utraty pakietów – służy do obserwacji obciążenia protokołem, haszowaniem i dyskiem. Maszyna testowa: Apple M2 Max (12 rdzeni, 64 GiB), macOS 27.0.1; `msync` działa w pętli lokalnej UDP na czterech portach z `serve` i `sync`, a `rsync 3.5.2` wykonuje kopiowanie katalogów lokalnych. Każdą grupę testów uruchamiano naprzemiennie 5 razy, przyjmując medianę; przed i po transferze weryfikowano pełne sumy kontrolne SHA-256, a logi debugowania wyłączono.

W synchronizacji przyrostowej `rsync` używa `--no-whole-file --modify-window=-1`, aby uniknąć pominięcia zmian subsekundowych przy domyślnym sprawdzaniu czasu modyfikacji z dokładnością do sekund; `rsync` stosuje `--delete`, a `msync` – `--no-gitignore`, zapewniając zgodność z `rsync` w zakresie pełnego katalogu.

Synchronizacja pełna:

| Scenariusz | Liczba plików | Rozmiar danych | msync | rsync -a | Stosunek czasu |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Obciążenie mieszane pojedynczego pliku |   1002 | 1153 MiB | 1227 ms |  1645 ms |  1.34x |
| Małe pliki         |   5000 |  9.6 MiB |  788 ms |   808 ms |  1.03x |
| Repozytorium kodu źródłowego       |   3009 | 62.5 MiB |  632 ms |   683 ms |  1.08x |
| Źródło crate       |   8227 |  425 MiB | 2682 ms |  2383 ms |  0.89x |

Szczytowe zużycie pamięci:

| Scenariusz           |   msync |   rsync |
| :------------- | ------: | ------: |
| Obciążenie mieszane pojedynczego pliku | 568 MiB | 9.2 MiB |
| Małe pliki         |  26 MiB | 9.3 MiB |
| Repozytorium kodu źródłowego       |  74 MiB |  10 MiB |
| Źródło crate       |  85 MiB |  23 MiB |

Synchronizacja przyrostowa: zmodyfikowano 4 KiB w największym pliku, a w scenariuszu pojedynczego pliku dodatkowo 1 MiB:

| Scenariusz           |        Wielkość zmian |   msync | rsync -a | Stosunek czasu |
| :------------- | ------------: | ------: | -------: | -----: |
| Obciążenie mieszane pojedynczego pliku | 1 MiB + 4 KiB | 1131 ms |   927 ms |  0.82x |
| Repozytorium kodu źródłowego       |         4 KiB |   78 ms |   129 ms |  1.65x |
| Źródło crate       |         4 KiB |   72 ms |   199 ms |  2.76x |

W scenariuszu pełnej synchronizacji pojedynczego pliku stabilny transfer `msync` wynosi ok. 539 MiB, podczas gdy `rsync` przesyła pełne 1153 MiB; teksty kompresowalne po zstd znacząco się kurczą, a niekompresowalne fragmenty losowe w zasadzie zachowują swój rozmiar. W scenariuszu przyrostowym `msync` przesyła jedynie 24–62 KiB sum kontrolnych fragmentów i zmienionych bloków, a pozostałe fragmenty wykorzystuje z lokalnych starych plików.

Przepustowość pętli lokalnej jest wystarczająca, a opóźnienie bliskie zeru, dlatego lokalna rekonstrukcja przyrostowa `rsync` jest już wystarczająco szybka i w rezultacie `msync` w przypadku przyrostu pojedynczego pliku działa wolniej niż `rsync`. Wąskim gardłem synchronizacji przyrostowej na łączach publicznych jest opóźnienie w obie strony, a nie lokalny dysk; w takich warunkach transfer blokowy i lokalne ponowne wykorzystanie plików przez `msync` dają większe korzyści – zobacz rzeczywiste dane z łącza publicznego w poprzedniej sekcji.

Szczytowe zużycie pamięci przez `msync` jest wyższe niż w przypadku `rsync`, głównie za sprawą puli stron odbiorczych w `hio` i okna w przesyłaniu w `mpath`. Obecnie rezerwacja odbywa się na poziomie szczytowym; w przyszłości można ją ograniczyć w zależności od MTU ścieżki i liczby bajtów w przesyłaniu.

Reprodukcja:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
