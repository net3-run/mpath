# Kontrola pościczenia wielościeżkowego

Dla każdej ścieżki logicznej zapewnia kontrolę pościczenia bez I/O, bez alokacji i bez obiektów trait: jako wejście przyjmuje próbki potwierdzeń, utraty pakietów i przekroczeń czasu, a jako wyjście generuje okno, pacing i decyzję o wysyłce. Czas jest przekazywany przez wywołującego jako `Instant`; kontroler nie uruchamia żadnego timera.

Wiele ścieżek w tym samym połączeniu utrzymuje niezależne instancje. Cztery algorytmy są statycznie rozdzielane za pomocą `match`; w trakcie działania można przełączać tryb w locie, dziedzicząc okno, RTT, bajty w locie i stan pacing.

## Porównanie wydajności

${ ./bench/overview.md }

## Użycie i interfejs

```rust
//! Demonstruje dostarczanie próbek potwierdzeń i strat pakietów, konsumowanie decyzji o wysyłce oraz zmianę trybu kontroli pościczenia w locie.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Warstwa transportowa zgłasza próbkę potwierdzenia ścieżki
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Kolejarz zapytuje, czy można wysyłać, oraz jaki jest górny limit jednorazowego wystrzału
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Zmiana trybu w locie, z zachowaniem okna, RTT, bajtów w locie i stanu pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Zdarzenie utraty pakietu powoduje cofnięcie okna Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ponowna zmiana dziedziczy zredukowane okno zamiast ponownego wolnego startu
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstrukcja i przełączanie

`Congestion::new(mode, cfg, now)` tworzy kontroler w zadanym trybie, `with_default(cfg, now)` używa `Highspeed`, `new_with_tuning` dodatkowo określa parametry silnika szybkiego, a `from_core` przywraca stan z istniejącego `CoreState`.

`switch_mode(mode, now)` zamienia algorytm w locie i zwraca `SwitchEvent` zawierający poprzedni tryb, nowy tryb oraz odziedziczone `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` służą do odczytu lub migracji stanu wewnętrznego.

### Wejście zdarzeniowe

Pola struktury `AckSample` obejmują `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` i `delivered_time`; `ack_delay` jest odejmowane od opóźnienia kolejki. `on_ack` zgłasza pojedyncze potwierdzenie, `on_ack_with` / `on_ack_rate` mogą dodatkowo dostarczyć próbkę przepustowości.

Pole `persistent` struktury `LossSample` oznacza, że kolejna runda odzysku nadal nie naprawiła straty. `on_loss` zgłasza utratę pakietu, `on_loss_detail(sample, repeat_loss)` za pomocą `repeat_loss` oznacza ponowną utratę pakietu ponownie wysłanego (LADR); powtarzająca się utrata w okresie chłodzenia po odzysku nie powoduje kolejnego zmniejszenia okna.

`on_timeout(now)` zeruje bajty w locie, obniża okno do dolnego limitu i ponownie rozpoczyna eksplorację. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` obsługują znacznik kongestii ECN, `refund_spurious_loss(byte)` zwraca bajty fałszywie sklasyfikowane jako utracone.

### Rejestracja i zapytania wysyłki

`on_sent(byte)` rejestruje liczbę bajtów przekazanych do karty sieciowej; `on_sent_at(byte, now)` zapisuje także moment wysyłki do obliczeń pacing; `on_overhead_at` rejestruje objętość wysyłki z narzutem nagłówkowym.

`decision(now)` zwraca `SendDecision`:

- `can_send`: czy bajty w locie są mniejsze niż okno.
- `pacing_delay`: jak długo trzeba czekać do otwarcia następnego okna czasowego pacing.
- `cwnd`, `inflight`: bieżące okno i bajty w locie.
- `burst_byte_max`: górny limit jednorazowego wystrzału, obliczany jako `min(limit konfiguracyjny, cwnd)`; w trybie `Smooth` dodatkowo ograniczony do 8 KiB. Wywołujący musi nadal wzięte minimum z MTU ścieżki i wolnego miejsca w kolejce wysyłki.

`pto()` zwraca szacowany czas przekroczenia dla ponownej wysyłki; przy braku próbek wynosi jedną sekundę. `pacing_wait_for(byte, now)` zwraca czas oczekiwania na wysłanie zadanej liczby bajtów.

`snapshot()` zwraca `CongestionSnapshot` zawierający `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` i `state`. Pola `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` mają szybki dostęp przez akcesory.

### Tryby

| Tryb        | Podejście                                                                                                            | Zastosowanie                              |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Szacowanie przepustowości i minimalnego RTT, rotacja ProbeBw i eksploracja zmniejszenia okna ProbeRtt                | Duże pliki, kopie zapasowe                |
| `Smooth`    | Dążenie opóźnienia kolejki do wartości docelowej, cykliczne odświeżanie bazowego RTT                                 | Aktualizacje w tle, wideo, gry            |
| `Balanced`  | Wolny start, wzrost trzeciej potęgi, cofnięcie po utracie zgodnie z RFC 9438 (beta = 0.7) i okres chłodzenia odzysku | Domyślny, ogólny                          |
| `Fixed`     | Stałe okno i stała prędkość pacing                                                                                   | Ograniczone łącze, testy deterministyczne |

Tryb `Highspeed` łączy szacowaną przepustowość dostaw, gradient opóźnienia kolejki i nachylenie utraty pakietów, aby regulować pacing. Gdy opóźnienie kolejki jest poniżej 10 ms i nie rośnie, straty traktowane są jako losowe: okno pozostaje bez zmian, a pacing jest kompensowany do `przepustowość / (1 − współczynnik straty)`, z limitem +25%; rzeczywiste zgubione pakiety uzupełnia selektywna ponowna wysyłka. Po wykryciu przycięcia przez token bucket ISP zamyka się zmierzoną przepustowość; po uwolnieniu limitu eksploracja odbywa się stopniowo: `2x → 4x → 8x`.

W trybie `Smooth` opóźnienie kolejki wynosi `rtt - min_rtt - ack_delay`; gdy nie przekracza ono progu i utrata nie pogarsza się, pomija się zmniejszenie okna o połowę. Bazowy RTT jest odświeżany po oknie 60 sekund. Górny limit jednorazowego wystrzału jest stały: 8 KiB.

Tryb `Fixed` ignoruje wpływ potwierdzeń i utraty na okno, aktualizując wyłącznie statystyki; nowa instancja używa stałej prędkości z konfiguracji, a przełączenie w trakcie działania kontynuuje bieżącą prędkość pacing.

### Konfiguracja

| Pole                 | Wartość domyślna | Znaczenie                                |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bajtów    | Okno początkowe                          |
| `min_cwnd`           | 2 400 bajtów     | Dolny limit okna                         |
| `max_cwnd`           | 64 MiB           | Górny limit okna                         |
| `pacing_gain_ppm`    | 1 000 000        | Zysk pacing w jednostkach ppm            |
| `burst_byte_max`     | 64 KiB           | Górny limit jednorazowego wystrzału      |
| `target_queue_delay` | 10 ms            | Docelowe opóźnienie kolejki dla `Smooth` |

W trybie `Fixed` pole `pacing_gain_ppm` oznacza stałą prędkość pacing w bajtach na sekundę, a nie zysk. Metoda `sanitized()` przycina okno i docelowe opóźnienie do rozsądnego zakresu.

### Kodowanie, dekodowanie i narzędzia numeryczne

Struktury `CongestionConfig`, `CongestionMode`, `CongestionState` i `CongestionSnapshot` implementują `Encode` i `Decode` z [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` jest kodowane jako mikrosekundy w formacie `u64`, a tryby i stany jako `u8`; niezdefiniowane wartości wyliczeń zwracają błąd. `SendDecision` i `HighspeedTuning` są używane wyłącznie lokalnie i nie wchodzą do formatu liniowego.

Moduł `num` dostarcza `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, korzystając z 64-bitowej arytmetyki ułamka stałego, aby omijać programowe dzielenie 128-bitowe; moduł `time` dostarcza `micro`; `MinMax` to filtr ekstremalnych wartości w oknie przesuwnym o złożoności O(1). Gdy konieczne jest samodzielne oszacowanie przepustowości dostarczania, można bezpośrednio użyć `DeliveryRateEstimator`, `RateSample` oraz `PktRateState`.

## Szczegóły oceny wydajności

${ ./bench/detail.md }
