# Koordynacja NAT traversalu niezależna od środowiska wykonania

`mpath-punch` odpowiada za nawiązanie połączenia między dwiema ścieżkami po NAT: wymienia typy NAT i adresy kandydujące obu stron, wybiera strategię bezpośredniego połączenia, stożkową, symetryczną lub relayową, a po pomyślnym wykryciu przekazuje łącze gotowe do przekazania sesji; w przypadku niedostępności UDP można zastosować jednoczesne otwieranie TCP.

Sama biblioteka crate nie operuje na gniazdach ani zegarze — cały ruch I/O odbywa się przez `PunchHost`, a wszystkie sygnały są wprowadzane przez `PunchSignal`, dzięki czemu ten sam zestaw strategii może działać zarówno w rzeczywistym środowisku wykonawczym `hio` w ramach [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), jak i w deterministycznym symulatorze [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Użycie i interfejsy

```rust
//! Demonstracja wyboru strategii NAT traversalu na podstawie typów NAT obu stron oraz weryfikacji pakietów testowych.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT stożkowy względem przewidywalnego NAT symetrycznego wykorzystuje przewidywanie portu po stronie symetrycznej
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Pakiet testowy ma stały rozmiar 32 bajtów i zawiera magic oraz sumę kontrolną CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Strona zdalna odpowiada pakietem Pong, zawierającym własny nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Pełny kod znajduje się w [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Wybór strategii

`select_punch_method(local, remote)` przekształca `NatType` obu stron na `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), a następnie na podstawie tabeli decyzyjnej zwraca `PunchMethod`:

- `Direct`: obie strony znajdują się w sieci publicznej — połączenie bezpośrednie.
- `Cone`: jedna ze stron ma NAT otwarty lub obie strony mają NAT stożkowy.
- `SymToCone`: kombinacja NAT stożkowego i symetrycznego.
- `BothEasySym`: obie strony mają przewidywalne NAT-y symetryczne.
- `TcpSimOpen`: w przypadku niedostępności ścieżki UDP wywołujący samodzielnie wybiera `TcpPuncher` — tabela decyzyjna nie zwraca tej wartości.
- `RelayOnly`: jedna ze stron ma nieznany typ NAT lub NAT hard symetryczny — można użyć tylko relayu.

### `PunchProfile` i adresy kandydujące

`PunchProfile` zawiera `nat`, przewidywalny krok `stride`, `nonce` służący do rozstrzygania konfliktów oraz maksymalnie `MAX_CANDIDATE_CNT` elementów `Candidate`. `Candidate` składa się z `LinkAddr`, priorytetu oraz flagi wskazującej, czy jest to adres refleksyjny. Implementuje `Encode` / `Decode`, dzięki czemu można go bezpośrednio umieścić w ładunku wiadomości kontrolnej.

### `PunchPacket`

Pakiet testowy ma stały rozmiar 32 bajtów; po magic i wersji następują kolejno `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` i `seq`, a na końcu 4 bajty sumy kontrolnej CRC32.

- `ping(session_token, sender_nonce, seq)` generuje pakiet testowy.
- `pong(local_nonce)` generuje odpowiedź.
- `encode_to(buf)` zapisuje dane w buforze i zwraca ich długość.
- `decode_verify(pkt)` weryfikuje długość, magic, wersję oraz CRC32.

### `PunchCoordinator`

Pełny przebieg koordynacji jednego NAT traversalu:

- `negotiate(signal, local, req_id)` wymienia `PunchProfile`, na podstawie wartości `nonce` określa `GlareRole` oraz zwraca profil zdalnej strony, wybraną metodę i rolę.
- `run_strategy(peer_key, role, ctx, strategy)` wykonuje strategię pod ochroną mechanizmów wycofywania, czarnej listy i wzajemnego wykluczania symetrycznego NAT traversalu, zwracając `Vec<PunchedPath>`.

`resolve_glare` deterministycznie rozstrzyga jednoczesne inicjowanie. `PunchBackoff` stosuje wykładnicze wycofywanie w zależności od liczby niepowodzeń, `PunchBlacklist` tymczasowo blokuje zdalną stronę po serii nieudanych prób, a `SymPunchLock` zapewnia, że w danym momencie uruchomiony jest tylko jeden wymagający zasobów symetryczny NAT traversal.

### Wbudowane strategie

- `ConePuncher`: po wymianie adresów kandydujących wysyła pakiety testowe w obu kierunkach — przeznaczony dla NAT-ów stożkowych.
- `SymPuncher`: `sym_to_cone()` służy do komunikacji ze strony stożkowej z symetryczną, a `both_easy_sym()` — gdy obie strony mają przewidywalne NAT-y symetryczne; wewnętrznie wykorzystuje `PortSpray` do rozpylania prób w okolicy przewidywanych portów.
- `TcpPuncher`: wykorzystuje ten sam lokalny port do jednoczesnego otwierania TCP i weryfikacji połączenia.

Wszystkie implementują `PunchStrategy` i udostępniają `method`, `signal_range`, `initiate` oraz `respond`, które wywołuje `PunchCoordinator`.

### `PunchHost` i `PunchSignal`

`PunchHost` abstrahuje I/O i zegar: alokuje i zwalnia bufory, wiąże gniazda UDP, wiąże pulę portów, wykonuje jednoczesne otwieranie TCP, uśpienia, pobiera bieżący czas, obsługuje adresy refleksyjne oraz ustawia TTL. Rzeczywiste implementacje znajdują się w `HioPunchHost` i `ObfsPunchHost` w module `mpath-hio`, a implementacja symulacyjna — w `SimPunchHost`.

`PunchSignal` wymaga jedynie wysyłania i odbierania `ControlMsg`. `CtlPunchSignal` umożliwia adaptację dowolnego `mpath_ctl::ControlChannel` do roli kanału sygnałowego.

### Powiązane biblioteki crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): typy NAT i kroki przewidywania.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): wiadomości kontrolne i kanały sygnałowe.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakcje łącza i adresu.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：gospodarz z rzeczywistymi socketami。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：gospodarz deterministyczny i symulacja NAT。
