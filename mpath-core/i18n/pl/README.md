# Protokół niezawodnej transmisji wielościeżkowej

`MpSession` to maszyna stanów niezawodnej transmisji wielościeżkowej, pozbawiona operacji I/O: wywołujący podaje otrzymane datagramy oraz `Instant`, a z niej pobiera datagramy oczekujące na wysłanie. Uścisk dłoni, niezależne przestrzenie numerów pakietów dla każdej ścieżki, selektywne ponowne przesyłanie między ścieżkami, harmonogramowanie strumieni oraz sterowanie przepychem są realizowane wewnątrz maszyny stanów.

W ramach jednego połączenia można dla danego strumienia wybrać kanał wysyłania `Control` / `Highspeed` / `Smooth`; każda ścieżka utrzymuje dwa kanały sterowania przepychem: szybki i płynny. Ścieżki można dodawać, wycofywać, przejmować na miejscu i ponownie wiązać — do zastosowań z wieloma kartami sieciowymi, migracją i przełączaniem awaryjnym.

Rdzeń nie zależy od asynchronicznej platformy uruchomieniowej. Format liniowy opiera się na [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algorytmy przepychu na [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), sterowanie asynchroniczne dostępne w [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) oraz [hio](https://atomgit.com/net3/hio).

## Wydajność

${ ./bench/overview.md }

## Użycie i interfejs

```rust
//! Demonstracja: utworzenie dwóch par `MpSession` bez platformy uruchomieniowej na pamięciowych kolejkach pętli i wymiana danych.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Pobranie datagramów oczekujących w bieżącej rundzie i przekazanie pakiet po pakiecie stronie przeciwnej
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Serwer ustawia z góry lokalny port, klient aktywnie dodaje ścieżkę serwera
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Ruchome uściski dłoni, aż obie strony wejdą w stan Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Otwarcie szybkiego strumienia uporządkowanego, zapis i zamknięcie
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Napędzenie rekonstrukcji po stronie przeciwnej, pobranie pełnych bloków
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` tworzy połączenie; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` zwracają stan połączenia

Wejście danych stanowią `on_datagram(path_id, &[u8], now)` oraz zero-copy `on_datagram_bytes(path_id, Bytes, now)`, zwracające liczbę zużytych bajtów. Wyjście danych to `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` lub `poll_transmit_into` interfejsu `TxSink`, zapisujące w miejscu do bufora wywołującego. `next_timer(now)` zwraca kolejny moment wymagający napędu

Interfejs strumieni: `open_stream(class, ordered)` tworzy strumień, `queue_send` / `queue_send_or_return` zapisuje, `finish_stream` kończy wysyłanie, `poll_chunk` pobiera `Chunk { stream, data, fin }`, `set_stream_class` przełącza kanał aktywnego strumienia w miejscu

Niezawodne datagramy na poziomie połączenia obsługują `max_datagram_payload`, `queue_datagram` oraz `poll_datagram`

### Zarządzanie ścieżkami

`add_path` / `add_path_with_caps` / `add_path_with_meta` dodają ścieżkę i zwracają jej identyfikator. `add_path_with_meta` wybiera początkowy MTU i górny limit rozpoznawania w zależności od rodziny adresowej: dla IPv4 od 1340 bajtów, limit 1472; dla IPv6 od 1200 bajtów, limit 1452; wskazówka o ramach Jumbo może sięgać 8972. Przy `MAY_FRAGMENT` pomija się rozpoznawanie w górę; gdy wspierane jest wysyłanie bez fragmentacji, `on_path_emsgsize` zwęża górny limit z zerowym RTT, a następnie rozpoznaje w górę z krokami platformy i wczesnego zatrzymania. Gdy małe pakiety przechodzą prawidłowo, a duże są kolejno tracone, rozpoznaje się czarną dziurę; po opuszczeniu do 1200 ponowne rozpoznawanie odbywa się z odstępem 3, 8, 15, 30 s.

- `add_path_at` przejmuje wycofane gniazdo na miejscu nową łącią, zachowując stan numerów pakietów linii
- `retire_path` / `retire_stale_path` wycofują określoną lub od dawna nieodpowiadającą ścieżkę; `free_path_slot_cnt` zwraca liczbę zwolnionych gniazd
- `rebind_path` ponownie wiąże stronę przeciwną po zmianie adresu; `find_rebind_path` wyszukuje ścieżki nadające się do ponownego powiązania
- `on_path_lost` oznacza utratę ścieżki; `drain_path` zamyka ją po opróżnieniu pakietów w drodze
- `register_peer_addr` / `is_known_peer` utrzymują akceptowane adresy strony przeciwnej; `observed_addr` / `announce_observed_addr` obsługują adresy obserwowane przez NAT

### Strumienie, przepych i datagramy

`StreamClass` dzieli się na `Control` (sygnalizacja i katalogi), `Highspeed` (obszerstwa frontowe) oraz `Smooth` (tło i niskie opóźnienie); kolejność harmonogramowania to `Control > Highspeed > Smooth`, przy czym `Smooth` zachowuje dolny próg przeciwko głodowaniu. `set_congestion_mode(mode, now)` przełącza tryb `mpath-cc` dla wszystkich nieniezawodnych ścieżek

`PathState` obejmuje `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` sprawdza, czy ścieżka nadal może obsługiwać ruch. `CloseReason` rozróżnia normalne zamknięcie, przekroczenie czasu oczekiwania, zajętość, błąd protokołu, odrzucenie, niezgodność wersji i niezgodność połączenia

### Obserwacja

`stats()` zwraca `SessionStats` zawierające stan, numer połączenia, liczbę ścieżek, liczbę aktywnych ścieżek, okno i bajty w drodze, tempo dostarczania i tempo pacingu, minimalny `srtt`, maksymalne opóźnienie w kolejkach, najgorszy współczynnik pakietów, liczbę ponownie przesłanych pakietów, bufor odbiorczy i kolejkę nadawczą

`path_stat_into(&mut Vec<PathStat>)` wypełnia migawkę per ścieżka z polami `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` umożliwiają zapytania pojedynczych wartości

### Format liniowy i FEC

Moduł `wire` eksportuje typy: 11-bajtowy nagłówek pakietu, skłądane ramki, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` oraz `PacketKind` — możliwe jest konstruowanie i weryfikowanie pakietów niezależnie od połączenia

Moduł `fec` eksportuje `FecEncoder`, `FecDecoder` oraz `FecParityFrame`, zapewniając korekcję błędów kodową przed transmisją niezależnie od połączenia; `fec_group_len` i `fec_parity_cnt` w `MpConfig` ustalają domyślne proporcje wewnątrz połączenia

### Konfiguracja

| Pole                               | Wartość domyślna | Znaczenie                                        |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | Początkowy i górny limit MTU                     |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | Okno połączenia                                  |
| `path_max`                         | 32               | Maksymalna liczba ścieżek                        |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | Opóźnione i rzadziej wysyłane potwierdzenia      |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | Utrzymanie życia i timeout bezczynności          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | Wielkość grupy FEC i liczba pakietów parzystości |
| `cc`                               | Domyślne         | Konfiguracja sterowania przepychem ścieżki       |

## Szczegółowy pomiar wydajności

${ ./bench/detail.md }
