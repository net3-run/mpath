# Wielodrogowa synchronizacja przyrostowa plików

`msync` to wierszowe narzędzie do synchronizacji przyrostowej, przeznaczone do pracy w warunkach wysokich opóźnień, losowych utrat pakietów i dystrybucji katalogów między sieciami; może być również wykorzystywane jako biblioteka do osadzania.

Tworzy kanał sterujący za pomocą [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) i automatycznie uruchamia po stronie zdalnej komponent odbierający, a następnie przeprowadza jednoczesne przekazywanie przez cztery kanały – dwustopniową sieć publiczną i sieć nakładkową. W przypadku niepowodzenia przekierowania portów przełącza się na wielowątkową agregację TCP w [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i adaptacyjnie bada MTU ścieżki za pomocą DPLPMTUD.

W warstwie danych wykorzystuje fragmentację treści za pomocą FastCDC, porównywanie skrótów zakresów, bezpośrednie przekazywanie przyrostowe w trybie zero RTT oraz przepływ ramek `Bytes` bez kopiowania, adaptacyjnie przekazując dane przez `zstd` z rzeczywistą prędkością łącza. Indeks katalogu to spłaszczona, posortowana tabela z skrótami prefiksów; fragmentacja dużych plików, obliczanie głównego hasha BLAKE3 oraz skrótów fragmentów odbywają się podczas jednego przejścia po dysku.

## Porównanie wydajności

${ ./bench/overview.md }

## Instalacja

Zarówno klient, jak i zdalny odbiornik muszą mieć zainstalowany `msync`. Jeśli po stronie zdalnej nie jest on zainstalowany, wiersz poleceń zwraca kod wyjścia `127` oraz komunikat z instrukcją instalacji:

```bash
cargo install msync
```

W przypadku integracji wyłącznie jako biblioteki do asynchronicznej synchronizacji przyrostowej można w pliku `Cargo.toml` wyłączyć domyślną funkcjonalność `cli` (używając `default-features = false`).

## Użycie

Składnia parametrów pozycyjnych jest zgodna z popularnymi narzędziami do synchronizacji katalogów. Po pierwszym nawiązaniu kanału sterującego przez SSH automatycznie następuje przekierowanie portów i jednoczesne przekazywanie:

```bash
# Przesyłanie lokalnego katalogu na zdalny serwer
msync -avz ./src user@host:/srv/assets

# Podgląd planu przyrostowego z wyłączeniem plików logów i tymczasowych
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Pobieranie z zdalnego serwera do lokalnego katalogu
msync -avz user@host:/srv/assets ./dst
```

W trybie bezpośredniego połączenia zdalny serwer nasłuchuje na wielu portach UDP; klient potrzebuje tylko jednego adresu wejściowego, a podczas uzgadniania połączenia automatycznie rozszerza się ono na wszystkie porty:

```bash
# Nasłuchiwanie na zdalnym serwerze; :0 powoduje przydzielenie portu przez system i utrzymuje go stałym w obrębie sesji
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Przesyłanie, pobieranie lub synchronizacja dwukierunkowa
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Badanie typu lokalnego NAT oraz adresów kandydatów dla dwustopniowej sieci publicznej i sieci nakładkowej
msync probe
msync probe --json
```

### Biblioteka do osadzania

```rust
//! Przykład wykorzystania `StandaloneSecretAuth`, `bind_listener`, `serve_conn` i `run_pull` do synchronizacji pobierania w pętli lokalnej w środowisku uruchomieniowym `hio` działającym na jednym wątku.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## Bezpieczeństwo

Tryby bezpośredniego połączenia UDP/TCP wymagają podania współdzielonego klucza (`--secret` lub `--secret-file`). Jego brak powoduje natychmiastowy błąd i zakończenie działania, bez przełączania się na domyślną wartość wbudowaną. Do testów lokalnych można użyć `--insecure-dev-secret`. Wywołania biblioteki, w których nie ustawiono `SyncConfig::session_key`, generują ostrzeżenie i używają publicznego klucza deweloperskiego; w środowisku produkcyjnym klucz musi być przekazany jawnie.

Dane w warstwie danych są szyfrowane za pomocą kierunkowego AES-256-GCM wywodzonego z klucza sesji, z weryfikacją każdego pakietu i ochroną przed odtworzeniem. Zmodyfikowane lub sfałszowane ramki sterujące są odrzucane już na etapie deszyfrowania. Klucze są maskowane w wyjściu `Debug`, a po zwolnieniu ich zawartość jest zerowana.

Rozwiązywanie ścieżek zapisu na dysk opiera się na deskryptorze pliku głównego katalogu synchronizacji: w systemie Linux priorytet ma `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, a w pozostałych systemach Unix kolejno sprawdzane jest `O_NOFOLLOW`, co zapobiega ucieczce poprzez linki symboliczne. Między weryfikacją a późniejszym otwarciem pliku według ścieżki nadal istnieje okno na jednoczesną podmianę; całkowite wyeliminowanie problemu TOCTOU wymagałoby zastąpienia operacji odczytu i zapisu na dysku operacjami względnymi wyłącznie na deskryptorach plików – jest to planowane na przyszłość.

## Buforowanie stanu

Katalog `.msync/` w głównym katalogu synchronizacji przechowuje indeksy fragmentów oraz punkt bazowy synchronizacji, co pozwala pominąć pliki, które nie uległy zmianie. Plik stanu zawiera 16-bajtowy znacznik kontrolny; po zapisaniu jest synchronizowany z dyskiem, a następnie odświeżany jest katalog nadrzędny. Uszkodzony lub ucięty podczas zaniku zasilania bufor jest odrzucany podczas ładowania, a jego zawartość odtwarzana jest na nowo jak przy pierwszej synchronizacji.

W tym samym katalogu jednocześnie dozwolona jest tylko jedna sesja zapisu: plik `.msync/state.lock` jest przejmowany za pomocą `File::try_lock`, a druga próba zapisu od razu kończy się błędem. W trybie prób katalog ten nie jest tworzony.

## Parametry

### Parametry ogólne

- `-a`, `--archive`: ustawienie domyślne dla synchronizacji archiwalnej, znacznik trybu kompatybilności, włączający rekurencyjne przetwarzanie katalogów.
- `-r`, `--recursive`: rekurencyjne skanowanie katalogów (włączone domyślnie).
- `-z`: włączenie domyślnego ustawienia kompresji transmisji `zstd`.
- `-v`, `--verbose`: wyświetlanie szczegółowych statystyk transmisji.
- `-q`, `--quiet`: tłumienie wyjścia niezawierającego komunikatów o błędach.
- `-P`, `--progress`: wyświetlanie telemetrii postępu transmisji.
- `-n`, `--dry-run`: symulacja planu synchronizacji bez zapisywania ani usuwania plików na dysku.
- `--stall-timeout <SECS>`: przerwanie operacji, jeśli przez określoną liczbę sekund nie dotrą żadne przyrostowe bajty lub nie nastąpi zapis na dysk (domyślnie `60`, `0` wyłącza to ograniczenie).
- `--exclude <PATTERN>`: wykluczenie ścieżek zgodnych z podanym wzorcem; parametr można podawać wielokrotnie.
- `--subdir <PATH>`: ograniczenie zakresu synchronizacji do względnego podkatalogu.
- `--no-gitignore`: brak odczytywania pliku `.gitignore`.
- `--ignore-file <PATH>`: określenie niestandardowego pliku z regułami ignorowania.
- `--delete`: synchronizowanie operacji usuwania po drugiej stronie.
- `--conflict <POLICY>`: strategia rozstrzygania konfliktów; dostępne opcje: `newest` (domyślnie) lub `keep-both`.
- `--watch`: ciągłe nasłuchiwanie zmian w systemie plików i synchronizacja przyrostowa.

### Transmisja i połączenia

- `-p`, `--ssh-port <PORT>`: nadpisanie portu połączenia SSH.
- `-i`, `--identity <KEY_PATH>`: określenie prywatnego klucza SSH; parametr można podawać wielokrotnie.
- `--remote-bin <BIN>`: ścieżka do `msync` uruchamianego po stronie zdalnej; domyślnie `msync`.
- `--strict-host-key <POLICY>`: polityka obsługi kluczy hosta SSH; dostępne opcje: `accept-new` (domyślnie), `strict`, `insecure`.
- `--tcp-only`: pominięcie przekierowywania portów UDP; po koordynacji przez SSH włączana jest wielowątkowa agregacja TCP w [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: liczba jednoczesnych portów UDP do agregacji, w zakresie `1..=8`; domyślnie `4`.
- `--tcp-conns <N>`: liczba jednoczesnych połączeń TCP w trybie awaryjnym TCP lub `--tcp-only`, w zakresie `1..=6`; domyślnie `3`, wszystkie połączenia współdzielą jeden losowo wybrany port nasłuchu.
- `--workers <N>`: liczba wątków obliczeniowych; `0` oznacza automatyczne przydzielenie.
- `--no-pin`: wyłączenie powiązania wątków z konkretnymi rdzeniami procesora.
- `--cc <MODE>`: tryb kontroli przeciążeń, dostępne: `highspeed` (domyślny), `smooth`, `balanced`.
- `--compress <LEVEL>`: poziom kompresji `zstd`, dostępne: `auto` (domyślny), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Uwierzytelnianie i wyjście

- `--secret <TEXT>`: wspólny klucz w trybie bezpośredniego połączenia.
- `--secret-ro`: uwierzytelnianie z uprawnieniami tylko do odczytu.
- `--secret-file <PATH>`: odczyt wspólnego klucza z pliku.
- `--insecure-dev-secret`: zezwolenie na użycie wbudowanych kluczy deweloperskich, wyłącznie do testów lokalnych.
- `--json`: wyjście danych telemetrycznych transferu w formacie JSON.
- `-V`, `--version`: wyświetlenie informacji o wersji.

### Polecenia podrzędne

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: nasłuchiwanie na katalogu; `--once` jest równoważne z `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: wysyłanie katalogu lub pojedynczego pliku.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: pobieranie do lokalnego katalogu.
- `sync <LOCAL_DIR> <PEER>`: synchronizacja dwukierunkowa.
- `probe`: wyświetlenie profilu lokalnego NAT i interfejsów, można łączyć z `--json`.

## Szczegóły testów wydajności

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Mikrobenchmark Criterion na pojedynczej maszynie (macOS arm64): jednoprzebiegowe przetwarzanie 64 MiB mieszanych danych za pomocą FastCDC + BLAKE3 – ok. 966 MiB/s; wstawienie 100 000 wpisów z płaskiego indeksu – ok. 21,1 ms (4,7 mln wpisów/s).

${ ./bench/detail.md }
