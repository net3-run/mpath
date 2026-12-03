# Architektura transmisji wielodrożniowej wielonośnikowej

`mpath` to niezależny wielodrożniowy stos protokołu transmisji, przeznaczony do węzłów międzyplatformowych o dużym opóźnieniu, wysokiej utracie pakietów i ograniczonej mocy obliczeniowej; korzysta z `hio` do zintegrowanego asynchronicznego sterowania trybem ukończonym i gotowym oraz puli buforów zero-copy, dekuplejąc nawiązanie płaszczyzny sterowania, przekłuwanie NAT, wielonośnikową transmisję i odbiór oraz per-strumieniowe sterowanie utłomieniem do wymiennej rodziny crate'ów.

## Granice modułów i topologia zależności

```mermaid
flowchart TD
  App["Aplikacja wyższej warstwy lub sieć wirtualna"] --> Boot["mpath-boot (przekłuwanie 4 kanałów dual-stack, STUN, jednoczesne otwarcie i wielokrotne użycie TCP)"]
  Msync["msync (wielodrożniowy silnik synchronizacji przyrostowej z wierszem poleceń)"] --> Boot
  Bbb["bbb (międzyplatformowy wielodrożniowy terminal sieci słabej, lokalna predykcja i nieinwazyjne ponowne połączenie)"] --> Boot
  Bbb --> BbbTerm["bbb-term (czysta maszyna stanów VT, synchronizacja różnic i lokalna predykcja)"]
  Boot --> Hio["mpath-hio (zero-copy runtime hio, nośniki UDP/TCP i warstwa montażu)"]
  Boot --> Obfs["mpath-obfs (maskowanie strumienia oparte na ihash i demultiplexing sesji O(1))"]
  Boot --> Punch["mpath-punch (strategia przekłuwania dual-stack, DualStackProfile i koordynator)"]
  Boot --> PubIp["mpath-pubip (detekcja publiczna dual-stack, BT IPv6 DHT i nasłuch sieci)"]
  Boot --> Ssh["mpath-ssh (natywny hio kanał sterowania SSHv2)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (wielozródłowe rozwiązywanie DoH i filtrowanie antyzatruwające)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O wielodrożniowa maszyna stanów)"]
  Hio --> Ctl["mpath-ctl (sterowanie startowe i zintegrowane sygnałowanie)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adresy łącza i AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion i wielostrategiczny statyczny enum)"]

  Sim["mpath-sim (publish=false dyskretna symulacja sieci i wielokrotne użycie retransmisji)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordynacja warstwy sterowania i przepływ przekłuwania

`mpath-ctl` zależy wyłącznie od `mpath-codec` i `thiserror`, bez sprzężenia z klasyfikacją NAT, strategią przekłuwania ani płaszczyzną danych. Różnego rodzaju sygnałowanie jest izolowane w przestrzeni routingu za pomocą zintegrowanej koperty komunikatu `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: inicjalizacja sesji i negocjacja metadanych wielodrożniowych
- `0x0100..=0x01FF`: wymiana profilu możliwości przekłuwania i dwustronna koordynacja antykolizyjna
- `0x0200..=0x02FF`: sygnałowanie współdziałania wieloportowego Cone UDP
- `0x0300..=0x03FF`: sygnałowanie predykcji portów symetrycznego NAT i skanowania częstotliwości
- `0x0400..=0x04FF`: sygnałowanie koordynacji jednoczesnego otwarcia TCP
- `0x8000..=0xFFFF`: rozszerzenie sterowania niestandardowego dla aplikacji wyższych warstw

```mermaid
sequenceDiagram
  participant A as Węzeł A (mpath-hio / symulacja)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Węzeł B

  A->>Ctl: Nawiązanie kanału sterowania (SSH stdio / retransmisja / bezpośrednie)
  Ctl-->>B: Utworzenie dwustronnego niezawodnego kanału sterowania
  Note over A,B: Ścieżka awaryjna gotowa — sesję można nawiązać przez RelayLink bez opóźnienia

  par Faza 1: wymiana profilu i arbitraż ról (0x0100)
    A->>B: PunchProfile (NatType, adresy kandydujące, local_nonce)
    B->>A: PunchProfile (NatType, adresy kandydujące, remote_nonce)
  end
  Note over A,B: Gdy obie strony równocześnie inicjują przekłuwanie, blokada antykolizyjna jest bezstanowo łamana przez local_nonce > remote_nonce

  alt Warunki bezpośredniego połączenia spełnione
    Note over A,B: Wybór strategii według macierzy 9x9 NAT (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate — współdziałające sygnałowanie czasowe
    B-->>A: PunchStrategy::respond — odpowiedź i przypisanie lokalnego gniazda
    A<-->B: Równoległe sondowanie tym samym handle i weryfikacja PunchPacket
    Note over A,B: Zero przełączeń fd — przekazanie Vec<PunchedPath> do agregacji wielodrożniowej w mpath-core
  else Zablokowanie przez symetryczną bramę lub wycofanie przez timeout ścieżki
    Note over A,B: Przejście do wycofania i ochrony listy czarnej, zachowanie ścieżki awaryjnej RelayLink
  end
```

## Projekt asynchroniczny i zero-copy

- Przekazanie własności trybem ukończonym: `AsyncLink<B: OwnedBuf>` zwraca bufor na tej samej drodze przez `send_to(dst, buf)` i `recv_from(buf)`, w połączeniu z `SlabPage` i `LocalSlabPool` zapewnia stały brak alokacji z heap, automatycznie włącza partię `UDP_SEGMENT` na Linuxie i działa bezszwowo na Windows oraz macOS.
- Dekuplowanie płaszczyzny sterowania i danych: `ControlBootstrap` i `ControlChannel` służą wyłącznie do początkowego sygnałowania nawiązania i dekupleowanej dystrybucji komunikatów, adaptując SSH stdio, retransmisję, niestandardowy transport lub startowanie bezpośrednie.
- Symetryczne wymienne przekłuwanie: `PunchStrategy<B, H>` łącznie encapsuluje stronę aktywną `initiate` i pasywną `respond`; strategie Cone, Sym (w tym EasyTier tablica 84/25 gniazd i pełnocykliczny LCG port spray) oraz jednoczesne otwarcie TCP są scalone w `mpath-punch`; `DualStackProfile` równolegle rywalizuje czterema niezależnymi kanałami: publiczny IPv4, publiczny IPv6, sieć nadkładana/lokalna IPv4 (Tailscale / LAN) i sieć nadkładana IPv6 — pierwsza trafiona ścieżka tworzy sesję, pozostałe kanały są agregowane online przez `HioMpPathAdder`; MTU ścieżki jest sondowane osobno dla IPv4 `1340->1472 B` i IPv6/sieć nadkładana `1200->1452 B`, z ochroną `dont_frag_ok`, zerowym RTT ograniczeniem `EMSGSIZE` oraz detekcją czarnych dziur mieszanych strumieni z obniżeniem klasy i ponownym sondowaniem.
- Asynchroniczne nieblokujące wielodrożniowe i per-strumieniowe harmonogramowanie utłomienia: każda blokująca ścieżka jest asynchronicznie opróżniana przez niezależne zadanie TX, eliminując blokadę HoL wolnych ścieżek; `StreamClass` przydziela `Highspeed` (dekuplowanie gradientu opóźnień i losowej utraty, adaptacyjny trTCM rate-limit z odblokowaniem ponownego sondowania) dla strumieni o wysokiej przepustowości i VOD oraz `Smooth` dla strumieni synchronizacji w tle, w połączeniu z ECF/BLEST niestacjonarnym harmonogramowaniem RTT, aby uniknąć mieszania się sieci publicznych i nisko-opóźnieniowych tuneli wywołującego blokadę przez zmienność kolejności; TCP sub-ścieżki deklarujące `RELIABLE_STREAM` pomijają pakietowe retransmisje i dwustopniowe sterowanie utłomieniem.

## Wybór symulacji sieci i wbudowana ramka

Porównanie powszechnych rozwiązań symulacji sieci w Rust:

| Rozwiązanie              | Mechanizm działania                                                                 | Poziom zastosowania                             | Zgodność z `hio` i maszyną stanów transmisji                                                                                                                   |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministyczny wirtualny zegar i składowe kolejki                                 | Stos UDP / QUIC                                 | Najbliższy konceptualnie, ale brak natywnego wsparcia dla `AsyncLink<OwnedBuf>` i macierzy wielodrożniowego NAT                                                |
| `turmoil`                | Intercepcja `tokio::net` z wstrzykiwaniem opóźnień i utraty                         | Serwisy rozproszone Tokio                       | Powiązany z `tokio`, niezgodny z sans-I/O i `hio`                                                                                                              |
| `madsim`                 | Zastąpienie runtimes Tokio i przejęcie zegara oraz źródła losowości                 | Testy deterministyczne klastra Tokio            | Silnie powiązany z `tokio`, wprowadza ciężkie sprzężenie runtime                                                                                               |
| `Linkem`                 | Linux `netns` i wirtualne karty sieciowe jądra `netem`                              | Czarnego pudełka binarnego na Linuxie           | Wymaga uprawnień root Linux, niemożliwe odtworzenie w milisekundach na macOS lokalnie                                                                          |
| [mpath-sim](./mpath-sim) | Deterministyczny zegar dyskretnych zdarzeń, `LinkProfile` i 9-stanowy wirtualny NAT | Rdzeń protokołu, przekłuwarka i sterownik `hio` | Zero zewnętrznych zależności runtime, obsługuje odtwarzanie w milisekundach utraty pakietów WAN, limitowania token bucket ISP i przekłuwania NAT w czasie 10 s |

Pakiet symulacyjny ma w `Cargo.toml` ustawione `publish = false`; problemy są najpierw odtwarzane i naprawiane offline w [mpath-sim](./mpath-sim), a następnie testowane na wielu maszynach w sieci publicznej.

## Lista modułów

Obszar roboczy zawiera 17 wysoko spójnych pakietów, z pełnym włączeniem zerowego `Arc` / `Mutex` / zmiennych atomowych oraz statyczną bramką pełnego `ihash`:

### Interfejsy podstawowe i warstwa protokołu

- [mpath-codec](./mpath-codec): koder/dekoder binarny, definiuje `Reader`, `Writer`, `Encode` i `Decode`.
- [mpath-link](./mpath-link): model adresów łącza i bitów możliwości bez sprzężenia runtime, definiuje asynchroniczne zero-copy `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): dekupleowana abstrakcja nawiązania płaszczyzny sterowania i kanału sygnałowania, definiuje `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` i podziałowy `ControlMsg`.
- [mpath-doh](./mpath-doh): wielozródłowy resolver DoH RFC 8484 oparty na `hio`, z wbudowaną białą listą IP startowych krajowych i zagranicznych, wyścigiem hedgingowym i filtrem antyzatruwającym.
- [mpath-nat](./mpath-nat): model 9-stanowy `NatType`, koder/dekoder STUN RFC 5389, `NatClassifier` oraz bezstanowy koder/dekoder NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): detekcja publiczna IPv4 / IPv6 dual-stack, ekstrakcja adresów sieci nadkładanych (Tailscale/WireGuard) w osobnych torach, BT IPv6 Mainline DHT (BEP 32 / BEP 42) i cold start z luster akademickich, międzyplatformowe nasłuch wydarzeń zerwania połączenia oraz bufor SPSC między rdzeniami.
- [mpath-obfs](./mpath-obfs): obsługuje szybką głowicę maskującą `ihash` (20 bajtów) oraz jednoprzebiegową sprzętową AEAD `AES-128/256-GCM` / `AEGIS-128L` (32 bajty), z demultiplexingiem sesji `O(1)` i 2048-bitowym oknem suwakiowym antyretransmisyjnym.

### Warstwa sterowania utłomieniem, rdzeń, przekłuwanie i runtime

- [mpath-cc](./mpath-cc): wielostrategiczny statyczny enum silnika sterowania utłomieniem (`Congestion` podnosi wspólny `CoreState`, obejmuje strategie `Highspeed`, `Smooth`, `Balanced`, `Fixed` oraz gorące przełączanie).
- [mpath-core](./mpath-core): czysta sans-I/O wielodrożniowa maszyna stanów ARQ, zapewnia niezależną przestrzeń numeracji pakietów, `FlightRing` stałodłużeniowy pierścień in-flight tracking, suwające bitmapy `RecvBitmap`, wielościeżkowe 64-bitowe `SNACK`, obniżenie częstotliwości `ACK_FREQUENCY`, wycofywanie `SkipSeq`, obejście `RELIABLE_STREAM`, mikroredundantną klonację pakietu końcowego oraz ścieżkę odbioru zero-copy `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): równoległa koordynacja przekłuwania dual-stack i implementacja wielostrategiczna, z wbudowanymi `DualStackProfile`, `PunchCoordinator` oraz strategiami Cone UDP (`0x0200`), predykcji i skanowania częstotliwości symetrycznego NAT (`0x0300`) i jednoczesnego otwarcia TCP (`0x0400`).
- [mpath-hio](./mpath-hio): jednordzeniowy asynchroniczny runtime zero-copy oparty na `hio` i nośnik transmisyjny, zapewnia `SlabPage`, `LocalSlabPool`, partię wysyłki i odbioru oraz offload `UDP_SEGMENT` / `ECN_ECT0`, 4-poziomowe bitmapy `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` z dynamicznym gorącym dodawaniem ścieżek oraz odzyskaniem slotów ścieżek martwych i `MpShardHandle`.
- [mpath-boot](./mpath-boot): wielokrotnie używana warstwa startowa przekłuwania 4 kanałów dual-stack, wyścigu UDP, jednoczesnego otwarcia TCP, gorącej agregacji i roamingu, przeznaczona do bezpośredniego podłączenia przez narzędzia wyższych warstw takie jak `msync` i `bbb`.
- [mpath-ssh](./mpath-ssh): natywna asynchroniczna implementacja kanału płaszczyzny sterowania SSHv2 oparta na `hio`, umożliwiająca przesyłanie `ControlMsg` przez strumienie standardowe bez wywoływania zewnętrznego procesu `ssh`.

### Terminale aplikacyjne, silnik synchronizacji i pakiet symulacyjny

- [bbb-term](./bbb-term): maszyna stanów terminala bez zależności runtime (parser VT, wyliczanie różnic siatki ekranu, renderowanie inkrementalne ANSI i lokalny silnik predykcji echa).
- [bbb](./bbb): międzyplatformowy interaktywny terminal wielodrożniowy do sieci słabych i narzędzie do wykonywania poleceń jednowierszowych, łączące pełnokanałowe przekłuwanie `mpath-boot`, predykcyjne echo `bbb-term` i bezszwowe automatyczne ponowne łączenie.
- [msync](./msync): wielodrożniowy szybki silnik synchronizacji przyrostowej oparty na chunkowaniu FastCDC, porównywaniu skrótów zakresów, zerowym RTT pushu inkrementalnym, `Rc<[ChunkMeta]>` i per-rdzeniowym SPSC `ComputePool`, adaptacyjnym przeźroczystym `zstd`, startowaniu przez SSH, losowej stałej puli wielu portów systemu operacyjnego i dekupleowanej równoległej transmisji UDP/TCP.
- [mpath-sim](./mpath-sim): deterministyczna symulacja sieci oparta na dyskretnych zdarzeniach, limitowanie token bucket ISP, wielokrotne użycie retransmisji `ChannelData` przez `RelayLink`, 9-stanowy wirtualny NAT oraz pakiet testowy iniekcji awarii end-to-end i przekłuwania NAT (`publish = false`).
