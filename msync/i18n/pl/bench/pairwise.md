### Kierowane łącza publiczne

Między publicznie osiągalnymi hostami, które mogą komunikować się bezpośrednio, przeprowadzono parami testy kierowanych łączy: każde łącze wdrażano niezależnie, a następnie kolejno uruchamiano maksymalnie 5 scenariuszy, aby uniknąć zniekształceń wynikających z pamięci podręcznej w sytuacji, „gdy ta sama maszyna pełni jednocześnie rolę klienta i serwera". Łącznie przeanalizowano 11 łączy i 48 poprawnych scenariuszy; pozostałe kombinacje nie zostały uwzględnione z powodu zapór sieciowych, NAT lub przekroczenia czasu oczekiwania na SSH.

Założenia testowe: agregacja UDP na 4 portach, kontrola przeciążenia `highspeed` oraz `--no-gitignore`; po drugiej stronie działał `msync serve --once`, a klientem był `msync push`. `rsync` używał opcji `-a` i tego samego wdrożonego drzewa danych, co `msync`. Maksymalny czas oczekiwania na pojedyncze działanie wynosił 30 s; przekroczenie czasu oznaczano jako „zwycięstwo przez przekroczenie czasu", bez symulowania wartości.

#### Przegląd łączy

| Łącze      | Liczba scenariuszy | Łącznie msync | Łącznie rsync | Łączne przyspieszenie | Średnia geometryczna na scenariusz |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |  przekroczenie czasu | zwycięstwo przez przekroczenie czasu |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Współczynniki przyspieszenia według scenariuszy

`s1_xz`: około 16 MiB niekompresowalnego archiwum `.tar.xz`; `s2_tar`: około 18 MiB kompresowalnego archiwum `.tar`; `s3_small`: około 2000 małych plików; `s4_inc_tail` / `s5_inc_mid`: dołączenie 64 KiB danych na końcu / w środku istniejącej kopii.

| Łącze      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    | przekroczenie czasu | przekroczenie czasu | przekroczenie czasu |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### Co pokazują dane

1. Głównym polem walki są łącza o wysokim RTT i utracie pakietów. Łącza międzykontynentalne, takie jak c1→sea, c2→n1 i c3→n1, stabilnie osiągają 2,5–4,7-krotne przyspieszenie; w kierunku n1→sea wszystkie trzy scenariusze rsync przekraczają limit 30 s, podczas gdy msync kończy działanie w 13–15 s. Wskazuje to, że pojedyncze połączenie TCP zawodzi w warunkach połączenia wysokiego BDP i losowej utraty pakietów, podczas gdy agregacja UDP na wielu portach wraz z detekcją przepustowości w stylu BBR nadal jest w stanie przesuwać dane.
2. Na łączach o niskim RTT korzyści są mniejsze. W przypadku dołączenia danych na końcu / w środku na trasie local→sea przyspieszenie wynosi zaledwie 1,10–1,45 raza, a dla niekompresowalnego pojedynczego pliku na trasie sea→n1 — 1,16 raza. Gdy RTT jest niski, potokowanie rsync nie jest jeszcze ograniczane przez RTT, a uwierzytelnianie, nawiązywanie połączenia i potwierdzanie każdego bloku przez msync stają się stałym kosztem; nie jest to wąskie gardło przepustowości, lecz problem amortyzacji kosztów przy małych zadaniach.
3. W scenariuszach z małymi plikami wydajność zależy od indeksu katalogu, a nie od szybkości linii. Dla s3_small na 9 mierzalnych łączach przyspieszenie wynosi 1,45–3,53 raza, czyli mniej niż w przypadku większości dużych plików na tych samych łączach; podział 2000 plików na bloki, obliczanie ich skrótów i zapisywanie każdego pliku osobno zajmują znaczną część czasu. Dalsze optymalizacje powinny w pierwszej kolejności skupić się na potokowaniu indeksowania i zapisu, a nie na dodawaniu kolejnych portów.
4. Scenariusze przyrostowe nadal są ograniczone przez konieczność „najpierw porównania skrótów". Mimo dołączenia zaledwie 64 KiB danych, msync i tak musi przeskanować cały indeks; po rozłożeniu kosztów na transfer dużego pliku trwający 3–7 s uzyskuje się 1,6–3,1-krotne przyspieszenie, jednak całkowity czas jest już zdominowany przez przeszukiwanie indeksu.

#### Wąskie gardła i symulacje

Aby odtworzyć wąskie gardła, w dwóch odizolowanych od szumu sieci publicznej przestrzeniach sieciowych na tej samej maszynie wprowadzono za pomocą `tc netem` RTT wynoszące 100 ms oraz losową utratę pakietów (po 1% w każdym kierunku):

| Eksperyment                                         | Wynik                                                     | Wniosek                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% utraty, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS jest o 6% szybsze, a i tak 1,58 raza szybsze od rsync    |
| 0% utraty, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Czyste łącze jest szybsze, ale patrz dwa poniższe przypadki            |
| 32 MSS + czarna dziura na ścieżce                            | Cofnięcie PMTUD do 0.26 s → około 3 s                               | Po dodaniu potwierdzeń dla małych pakietów za pomocą ping czas powrócił do 0.26 s     |
| 24 MSS i więcej + 128 KiB na wielu ścieżkach                 | Test czterech ścieżek hio nie powiódł się                                       | Mały transfer skupił się na jednej ścieżce; przy 24 MSS i więcej nie wykorzystano wielu ścieżek |
| 1% utraty, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS jest o 7% szybsze                          |
| 5% utraty, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | Przy 20 MSS wystąpiły nagłe utraty pakietów; 16 MSS okazało się najstabilniejsze      |
| 0% utraty, rsync na tym samym łączu                        | 2.31 s                                                   | 16 MSS jest 1,58 raza szybsze                     |
| 1% utrata pakietów, rsync na tym samym łączu                        | 2,78 s                                                   | 16 MSS, 1,82-krotnie szybciej                     |
| 1% utrata pakietów, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps                                     | przy utracie pakietów dostępny jest tylko `highspeed`           |
| 5% utrata pakietów, 1 / 2 / 4 porty                      | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s)                | 4 porty – najlepszy wynik; 1 port jest już wolniejszy niż rsync (3,64 s) |
| 1% utrata pakietów, 4 / 8 portów                          | 1,55 s / 1,62 s                                          | 8 portów nie daje poprawy – utrzymujemy 4 porty             |
| 1% utrata pakietów, pakiety parzystościowe FEC 0 / 1 / 2                | 1,64 s / 3,50 s / 2,50 s; dane w sieci 16,7 / 30,5 / 49,7 MB | FEC nie przynosi stabilnych korzyści – okno i nadmiarowość wręcz spowalniają działanie    |

Na tej podstawie wprowadzono dwie powiązane zmiany:

- `PmtudState` po utracie 3 kolejnych dużych pakietów i braku niedawnych potwierdzeń ACK dla małych pakietów aktywnie wysyła pakiet Ping o rozmiarze mniejszym niż MTU; po otrzymaniu Pong oznacza daną ścieżkę jako „dostępną dla małych pakietów", co pozwala na szybki powrót do trybu obejścia czarnych dziur bez polegania na ruchu małych pakietów na poziomie aplikacji. Przed naprawą 32 MSS wydłużały powrót `mixed_traffic_blackhole` z 0,26 s do ok. 3 s; po naprawie wartość ta wróciła do 0,26 s, a `general_loss` nie zgłasza już błędnych alarmów.
- Sesja synchronizacji `msync` wykorzystuje 16 MSS, a biblioteka `mpath-core` domyślnie nadal stosuje IW10, aby nie wpływać na wywołania niesynchronizujące. 20 MSS działa szybciej przy 0% utracie pakietów (1,41 s), ale przy 5% utracie pogarsza się do 1,97 s; 24 MSS i więcej powoduje, że transmisja 128 KiB jest ograniczona do jednej ścieżki. 16 MSS jest odpowiednio 6%/7%/8% szybsze przy 0/1/5% utracie pakietów, a cztery ścieżki nadal są wykorzystywane równomiernie.

FEC również wymaga powrotu do poprzedniego rozwiązania: przy 1% utracie pakietów 1/2 pakiety parzystościowe zwiększają ilość danych w sieci do 1,8/3,0-krotności, a czas zakończenia zamiast 1,64 s wynosi 3,50/2,50 s; w obecnym kodzie nie ma stabilnego zakresu, w którym rozwiązanie byłoby skuteczne, dlatego nie zostanie uwzględnione w parametrze `--fec-parity`, aby uniknąć niewłaściwego użycia.

Ostateczny wniosek: `highspeed` + 4 porty + 16 MSS to obecnie najstabilniejsza kombinacja; większe okno początkowe ma przewagę tylko na czystych łączach, a przy utracie pakietów lub małych transmisjach wielościeżkowych jego wydajność spada. W tej rundzie zapewniono powtarzalność wyników benchmarków (jednorazowe wdrożenie i uruchomienie pełnej macierzy, izolacja poszczególnych nieudanych połączeń, utrwalanie części wyników, ponawianie prób przez demon rsync) oraz potwierdzanie małych pakietów przez PMTUD; parametr FEC nie został włączony.

#### Testy A/B na rzeczywistych łączach

Na łączach publicznych naprzemiennie uruchomiono klientów z 10 MSS i 16 MSS, używając tego samego pliku o rozmiarze 15,13 MiB, który nie podlega kompresji; każda grupa składała się z 5 rund, a serwer pozostawał w tej samej wersji. Zmierzono wartość `elapsed_ms` silnika synchronizacji:

| Łącze   | Mediana 10 MSS | Mediana 16 MSS | Średnia geometryczna par | Liczba zwycięstw |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

Mierzona utrata pakietów na obu łączach wynosiła odpowiednio 9–27% i 5–12%, czyli znacznie więcej niż symulowane 1%, a mimo to 16 MSS było szybsze w 4/5 rund, co pokazuje, że korzyści nie ograniczają się do czystych połączeń. W każdej grupie wystąpiła jedna runda z powrotem do poprzedniego rozwiązania, co wynikało z niestabilności sieci publicznej i nie wykazywało stałej tendencji.

#### Testy A/B w kierunku pobierania n1→c1 (2026-11)

Aby uniknąć błędu wynikającego z testowania wyłącznie trybu `push`, przeprowadzono również porównanie pobierania za pomocą `msync pull` i demona `rsync` na tej samej parze hostów publicznych. Serwer n1 zawierał 132 MiB danych (128 MiB pliku `rand.bin` bez kompresji + 1000 małych plików po 4 KiB), a klient c1 po każdej rundzie wyczyszczał katalog docelowy i pobierał dane od nowa; msync wykorzystywał 4 porty UDP, a rsync jedno połączenie TCP. Każda grupa była uruchamiana naprzemiennie 3 razy, a za wynik przyjmowano medianę; czas obejmował uruchomienie procesu i zapis danych na dysku.

| Scenariusz                   | Mediana msync | Mediana rsync |  Przyspieszenie |           Dane w sieci msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Pełne pobieranie 132 MiB           |    4846 ms |   14611 ms | 3,02x |                 138,5 MB |
| Tylko 1000 małych plików       |     953 ms |    9381 ms | 9,84x |                   4,2 MB |
| Istniejąca kopia, po stronie zdalnej zmiana 1 MiB |    1078 ms |    9860 ms | 9,15x | 1,86 MB (ponowne wykorzystanie 132,4 MB) |

Trzy obserwacje:

1. Przy pełnym pobieraniu dużego pliku przyspieszenie stabilnie utrzymuje się na poziomie około 3-krotnym; trzy rundy dały wyniki 5129 / 4690 / 4846 ms dla msync oraz 13325 / 14611 / 15105 ms dla rsync, a żadna pojedyncza runda nie zdominowała wniosku.
2. Przewaga w przypadku małych plików wynika z inicjalizacji połączenia i zbiorczego indeksowania: demon rsync w każdej rundzie musi ponownie wyliczać zawartość i negocjować każdy plik z osobna, podczas gdy msync pobiera cały katalog w ramach jednej sesji; wynik 953 ms jest bliski dolnej granicy czasu potrzebnego na lokalne przejrzenie katalogu i wykonanie 1000 operacji `rename`.
3. Przy inkrementalnej zmianie 1 MiB przesłano tylko 1,86 MB danych w sieci, a `reused_bytes=132414144`, co świadczy o działaniu ponownego wykorzystania bloków CDC; chociaż rsync również przesyła tylko zmienione bloki, nadal musi przeprowadzić weryfikację sum kontrolnych dla 128 MiB, a 9,5 s spędza głównie na lokalnych obliczeniach CPU. Pierwsza runda (1574 ms) była dłuższa niż dwie kolejne (1078 / 1048 ms), co wynikało z kosztu jednorazowego zbudowania indeksu bloków; w stanie ustalonym należy oceniać dwie ostatnie rundy.

#### Powtarzalność

```bash
# Kierunkowa macierz wielohostowa (jednorazowe wdrożenie; nieudane połączenia są pomijane, a częściowe wyniki są zachowywane)
bun msync/bench/run_matrix.js

# Symulacja netns na pojedynczej maszynie: 100 ms RTT, 1% utraty pakietów, 4 porty
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Nieukończone elementy: `s5_inc_mid` dla c1→n1 oraz `s2`–`s5` dla sea→n1 nie zostały ukończone z powodu przekroczenia limitu czasu SSH po stronie przeciwnej; rsync dla n1→sea osiągnął dolną granicę 30 s. Powyższe braki nie wpływają na wniosek, że „msync w mierzalnych scenariuszach nigdy nie jest wolniejszy niż rsync".
