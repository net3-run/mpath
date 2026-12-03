# Wieloplatformowy, wielościeżkowy terminal dla słabych łączy

`bbb` to wieloplatformowy terminal interaktywny do pracy przy słabych łączach oraz narzędzie do wykonywania pojedynczych poleceń. Wykorzystuje [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) do inicjowania płaszczyzny sterowania SSH i automatycznego uruchamiania sesji zdalnych, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) do równoczesnego przeprowadzania czterokanałowego przebijania NAT-ów UDP przez publiczne IPv4 / IPv6, sieć nakładkową i LAN oraz agregacji współdzielonych połączeń TCP, natomiast [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) zapewnia synchronizację stanu, przekazywanie stylu kursora i lokalne przewidywanie naciśnięć klawiszy.

Wszystkie sesje współdzielą pulę portów tego samego demona działającego w tle. Po przełączeniu między Wi-Fi a siecią komórkową lub chwilowej utracie dostępu do sieci automatycznie ponawiane jest przebijanie NAT-ów i przywracana jest pierwotna sesja, bez wychodzenia ze zdalnego terminala ani przeładowywania `tmux`.

## Porównanie wydajności

${ ./bench/overview.md }

## Instalacja

Uruchom `bbb` po obu stronach. Po zbudowaniu w tym repozytorium można dystrybuować program zgodnie z konfiguracją `~/.config/action` albo skompilować go bezpośrednio lokalnie:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Użycie

Składnia logowania interaktywnego i pojedynczych poleceń jest zgodna ze `ssh`; w przypadku TTY i poleceń zdalnych PTY jest automatycznie przydzielany lub pomijany zgodnie z konwencjami SSH.

```bash
# Interaktywne logowanie do zdalnego terminala
bbb user@host

# Wykonanie pojedynczego polecenia zdalnego (bez przydzielania PTY)
bbb user@host ls -la

# Wymuszenie przydzielenia PTY w celu uruchomienia zdalnego programu interaktywnego
bbb -t user@host tmux attach

# Bezpośrednie połączenie ze znanym portem demona i UUID sesji, z pominięciem SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Ponowne uruchomienie zdalnego demona (do wykonania po aktualizacji zdalnego bbb)
bbb --restart user@host

# Ponowne uruchomienie wyłącznie lokalnego demona
bbb --restart

# Wyświetlenie procesów bbb na komputerze lokalnym oraz stanu połączeń i przebijania NAT-ów
bbb --status

# Jednoczesne wyświetlenie stanu hosta zdalnego (pobranie jednej migawki przez SSH)
bbb --status user@host

# Wyjście w formacie maszynowym
bbb --status --json
```

W przypadku niezgodności protokołów inicjowania klienta i zdalnego `bbb` niezgodność wersji jest zgłaszana bezpośrednio na etapie inicjowania, bez cichej degradacji. Po zaktualizowaniu plików binarnych po obu stronach użyj `bbb --restart user@host`, aby zdalny demon zaczął używać nowego pliku binarnego; ponowne uruchomienie zakończy sesje aktualnie działające w tym demonie.

### Parametry wiersza poleceń

- `-t`, `--tty`: wymusza przydzielenie pseudoterminala nawet po określeniu polecenia zdalnego.
- `-T`, `--no-tty`: wyłącza przydzielanie pseudoterminala; nie można łączyć z `-t`.
- `-p`, `--port <PORT>`: zastępuje zdalny port SSH.
- `-i`, `--identity <PATH>`: określa ścieżkę do klucza prywatnego SSH.
- `--ssh-host-key <POLICY>`: polityka kluczy hostów SSH; dostępne wartości: `strict`, `accept-new` (domyślnie), `no`.
- `--remote-bin <BIN>`: nazwa pliku wykonywalnego `bbb` uruchamianego zdalnie przez SSH; domyślnie `bbb`.
- `--predict <MODE>`: przewidywanie lokalnego echa; dostępne wartości: `always` (domyślnie), `adaptive`, `never`, `experimental`.
- `--ports <N>`: liczba portów UDP wiązanych równolegle dla każdej rodziny adresów, zakres `1..=8`, domyślnie `4`.
- `--tcp-only`: wyłącza przebijanie NAT-ów UDP i korzysta bezpośrednio ze współdzielonego kanału TCP.
- `--timeout <SEC>`: liczba sekund bez komunikatów heartbeat i pakietów danych, po której zwalniany jest PTY zdalnej sesji; domyślnie `86400`, wartość `0` wyłącza zwalnianie.
- `--daemon-idle <SEC>`: liczba sekund, po których demon kończy pracę i usuwa gniazdo, gdy liczba sesji spadnie do zera; domyślnie `60`, `0` oznacza pracę ciągłą.
- `--sock <PATH>`: zastępuje ścieżkę gniazda Unix lokalnego demona na poziomie użytkownika.
- `--restart`: ponownie uruchamia demona na poziomie użytkownika; z argumentem `[user@]host` ponownie uruchamia demona na tym hoście przez SSH, bez niego — na komputerze lokalnym.
- `--direct <ADDR>`: łączy się bezpośrednio z punktem końcowym UDP/TCP działającego demona, z pominięciem SSH.
- `--uuid <HEX>`: 32-znakowy szesnastkowy klucz sesji używany z `--direct`.
- `--status`: wyświetla stan demona i sesji na komputerze lokalnym; z `[user@]host` wyświetla również stan zdalny.
- `--json`: wyświetla wyniki `--status` lub `--ls` w formacie JSON.
- `--daemon`: jawnie uruchamia program w trybie demona działającego w tle i współdzielącego porty.
- `--serve-session`: przeprowadza inicjowanie ramek `MPCTL1` przez standardowe wejście i wyjście, przekazując pojedynczą sesję pod zarząd demona na poziomie użytkownika.
- `--ls`: wyświetla aktywne sesje w lokalnym demonie na poziomie użytkownika.
- `--attach <ID>`: ponownie podłącza PTY aktywnej sesji lokalnej i synchronizuje pełny ekran, począwszy od ramki 0; w TTY można użyć `Ctrl-^ d`, aby zachować sesję zdalną i odłączyć się, lub `Ctrl-^ .`, aby przerwać połączenie.
- `--kill <ID>`: kończy aktywną sesję o podanym 32-znakowym szesnastkowym identyfikatorze sesji.

### Wyświetlanie stanu

`bbb --status` odczytuje wersjonowane migawki zapisywane przez każdy proces w katalogu uruchomieniowym, domyślnie `<socket 目录>/bbb-stat/<pid>.stat`; są one odświeżane co sekundę, a po zakończeniu procesu lub 30 sekundach utraty z nim łączności — usuwane. W związku z tym:

- Między `--status` a demonem nie ma żadnych dodatkowych komunikatów IPC, a zatem nie występuje też sprzężenie wersji protokołu;
- stan można odczytywać nawet, gdy demon przestanie odpowiadać lub zanim łączność sieciowa zostanie przywrócona;
- rozmiar migawki ma stały górny limit, a tabela ścieżek zawiera maksymalnie 32 pozycje, więc nie rośnie liniowo wraz z liczbą ścieżek.

Dane wyjściowe składają się z trzech sekcji: `daemon` zawiera porty nasłuchu, liczbę sesji i politykę kończenia pracy w stanie bezczynności; `client` zawiera informacje o drugiej stronie, czas trwania sesji, etap, RTT i utratę pakietów, łączne liczniki danych wysłanych i odebranych oraz liczbę ścieżek; `paths` zawiera dla każdego slotu typ toru, stan, RTT, utratę pakietów, okno, dane w trakcie przesyłania, łączne liczniki danych wysłanych i odebranych oraz adresy lokalne i zdalne. W terminalu poszczególne elementy są kolorowane zgodnie ze stanem; poza terminalem lub przy użyciu `--json` wyjście ma postać zwykłego tekstu albo JSON.

### Przywracanie łączności przy słabych łączach

Przywracanie łączności jest domyślnie włączone i nie wymaga konfiguracji. Po 600 ms ciszy klient uznaje łączność za utraconą i podejmuje jej przywracanie w następującej kolejności:

1. ponowne przebicie NAT-u przy użyciu ostatnio znanego adresu kandydującego (UDP, budżet 2,5 s);
2. równoległe bezpośrednie połączenie ze współdzielonym portem TCP drugiej strony; wygrywa próba, która zakończy się powodzeniem jako pierwsza;
3. jeśli obie próby zakończą się niepowodzeniem, ponowne inicjowanie przez SSH: uruchomienie zdalnego `--serve-session`, wymiana najnowszych profili przebijania NAT-ów obu stron, ponowne przebicie NAT-u przez serwer do nowego adresu klienta oraz dynamiczne dołączenie nowego łącza do tej samej sesji mpath (UUID pozostaje niezmieniony, a zdalny PTY i stan strumieni zostają zachowane).

Podstawą uznania łączności za utraconą są pakiety odbierane przez klienta. Aby zapobiec błędnemu zaklasyfikowaniu bezczynnych sesji, demon w stanie bezczynności wymusza co sekundę wysłanie synchronizacji stanu (PTY) lub 2-bajtowego komunikatu heartbeat (exec), a także natychmiast odpowiada na każdy heartbeat klienta; procedura przywracania rozpoczyna się dopiero przy rzeczywistej ciszy w obu kierunkach. Krok 3 wykorzystuje SSH, czyli zwykłe wychodzące połączenie TCP, do ponownego uzgodnienia adresów kandydujących; operacja `CreateSession` na serwerze jest idempotentna dla tego samego UUID — następuje jedynie ponowne przebicie NAT-u, bez odtwarzania sesji. Łączny budżet pojedynczej próby przywrócenia wynosi 60 s, a po niepowodzeniu kolejne próby są podejmowane z odstępami 2/3/5/8/10 s.

Jeśli sesja po stronie serwera już nie istnieje (np. zdalny `--timeout` wygasł lub demon został ponownie uruchomiony), ponowne inicjowanie utworzy nową sesję, `conv_id` starego łącza przestanie pasować, a przywracanie zakończy się niepowodzeniem. W takiej sytuacji użyj `bbb --restart user@host`, aby wyczyścić stan i połączyć się ponownie.

Przełączniki diagnostyczne (nie należy ich ustawiać podczas normalnego użytkowania): `BBB_ROAM_TEST_SEC=<sekundy>` wymusza jednokrotne przywrócenie łączności, gdy sesja osiągnie podaną liczbę sekund; `BBB_ROAM_TEST_SSH_ONLY=1` pomija dwa pierwsze kroki i wykonuje wyłącznie ponowne inicjowanie przez SSH.

### Demon i bezpieczeństwo

- Po znormalizowaniu katalogu gniazda sprawdzani są jego właściciel i uprawnienia `0700`, a samo gniazdo ma uprawnienia `0600`.
- Przed pierwszym pakietem klienci o innym UID są blokowani na podstawie `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Demon przejmuje wyłącznie nieaktualne gniazda, których ścieżka jest dokładnie zgodna z wartością `--sock` podaną w wierszu poleceń oraz z jego własną ścieżką, a druga strona zakończyła działanie lub nie odpowiada.
- W systemie Linux używane są `pidfd_open` + `pidfd_send_signal`; w pozostałych systemach Unix tożsamość jest ponownie weryfikowana w tle, co eliminuje problem TOCTOU związany z ponownym użyciem PID.
- Wejście PTY, stdin exec (Unix) i kolejki wyjściowe demona mają limit backpressure wynoszący 4 MiB, co pozwala uniknąć blokowania lub przeciążenia całego komputera.

## Szczegóły testów wydajności

${ ./bench/detail.md }
