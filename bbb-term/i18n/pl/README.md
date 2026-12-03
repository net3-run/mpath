# Maszyna stanów terminala, synchronizacja stanów i lokalna predykcja

`bbb-term` to silnik terminala o zerowym narzucie w czasie działania i bez zewnętrznego I/O, złożony z parsera VT500/xterm/OSC, algorytmu różnicowania ekranu, protokołu synchronizacji stanów (SSP) oraz adaptacyjnej predykcji klawiszy; kompresję i kodowanie realizują [autozstd](https://crates.io/crates/autozstd) oraz [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Po stronie serwera wyjście terminala jest parsowane do stanu siatki, a przesyłane są wyłącznie migawki różnic ekranu; klient zbiega do spójnego obrazu nawet przy utracie pakietów, roamingu lub w sieciach o dużym opóźnieniu.

## Wydajność

${ ./bench/overview.md }

## Użycie i interfejs

```rust
//! Demonstracja `SspHost`, synchronizacji z fragmentacji do `SspClient`, różnicowania ekranu i lokalnej predykcji wejścia.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // Klient kolejkuje klawisze i natychmiast wykonuje adaptacyjny podgląd predykcyjny na lokalnej warstwie ekranu
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Zdalny PTY echo-odtwarza znaki i pakuje skompresowane fragmenty stanu SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klient rekonstruuje fragmenty stanu i zbiega potwierdzone predykcje lokalne
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // Koduje przyrostowe klatki stanu i odtwarza lokalnie, generując sekwencje sterujące ANSI do odświeżenia terminala
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### Analiza terminala i siatka ekranu

- `VtParser::feed`: skanuje ciągłe wydrukowalne segmenty ASCII oraz sekwencje CSI / OSC / SGR / DECRQM / protokołu klawiatury Kitty / `DECSCUSR` (styl kursora) i aktualizuje `Screen`; obsługuje zestaw znaków DEC tabulators, tryb wstawiania `IRM`, niestandardowe pozycje tabulacji, ograniczanie granic `CUU`/`CUD` wewnątrz obszaru przewijania, a także tryby `?5` (inwersja), `?1007` (przewijanie alternatywne) i `?1048` (zapis pozycji kursora).
- `Screen`: utrzymuje bufor główny i zapasowy oraz obszary przewijania; każda komórka `Cell` ma stały rozmiar 8 bajtów, kolory przechowywane są we współdzielonej na ekranie `StyleTable`; ekran 200×60 zajmuje ok. 96 KiB.
- Klastry grafemiczne: znaki diakrytyczne złożone, zero-szerokościowe połączenie `U+200D`, selektor wariantu `U+FE0F` i flagi regionalne pozostają nienaruszone podczas analizy, różnicowania i renderowania ANSI; wiersze czystego tekstu nie alokują dodatkowej pamięci.

### Różnicowanie stanów i renderowanie sekwencji terminala

- `encode_diff_to_vec` / `decode_apply_diff`: kodowanie i dekodowanie przyrostowych klatek zawierających wierszowe obszary zmienionych danych i minimalne wskaźniki przewijania.
- `render_ansi`: zapisuje bezpośrednio do `Vec<u8>`, emitując jedynie minimalną lokalizację kursora, przełączenia kolorów, lokalne kasowanie i sekwencje powtórzeń znaków `REP`; inwersja `DECSCNM` i przewijanie alternatywne `?1007` są synchronizowane z zewnętrznym terminalem przy zmianie trybu.

### Protokół synchronizacji stanów i predykcja wejścia

- `SspHost` / `SspClient`: zapewniają okno agregacji 8 ms, fragmentowanie klatek z ponowną transmisją wg prędkości łącza, potwierdzenie zbieżności i synchronizację rozmiaru terminala; podczas synchronicznego wyjścia `DEC 2026` agregują pełną klatkę, po utracie klatki najpierw ponownie wysyłają z potwierdzonego snapshotu.
- `PredictionEngine`: wspiera cztery tryby: `Adaptive`, `Always`, `Never`, `Experimental`. Wstawianie i backspace w wierszu przesuwają cały tekst po kursorze odpowiednio w prawo lub w lewo; wiersze z szerokimi znakami i klastrami grafemicznymi degradują się do nadpisywania; nowe znaki dziedziczą styl komórki po lewej, a właściwy styl propagowany jest po potwierdzeniu przez serwer. Niezgodność unieważnia tylko daną generację predykcji i późniejsze; w scenariuszach bez echa (np. pola hasła) potwierdzenie nigdy nie następuje; przed potwierdzeniem predykcja nie jest wyłączana (histereza), przy długim braku potwierdzenia wyświetlane jest podkreślenie sygnalizujące zatory. `StatusBanner` może renderować pasek powiadomień o ponownym łączeniu i słabym sygnale.

## Szczegółowy raport wydajności

${ ./bench/detail.md }
