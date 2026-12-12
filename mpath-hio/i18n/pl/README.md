# Warstwa adaptacyjna transferu multipath oparta na hio

`mpath-hio` łączy sesje sans-I/O z [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) z runtime [hio](https://atomgit.com/net3/hio).

Jeden task reaktora trzyma stan sesji, kilka tasków nadawczo-odbiorczych napędza niższe łańcuchy, a wywołujące strony w innych wątkach komunikują się z reaktorem przez ograniczone uchwyty fragmentów. Ten crate służy wyłącznie do adaptacji: pula stron zerokopiowych, nośniki UDP/TCP, multiplexowanie wspólnych portów i host punch, bez ponownej implementacji runtime i harmonogramowania hio.

## Porównanie wydajności

${ ./bench/overview.md }

## Użycie i interfejs

```rust
//! Demonstruje utworzenie dwułańcuchowej sesji multipath UDP w runtime hio i transmisję jednego strumienia.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Serwer wiąże dwa łańcuchy UDP na porcie 0; rzeczywiste zajęcie portu następuje dopiero po accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klient wiąże dwa łańcuchy pod tym samym adresem i tworzy dwie symetryczne ścieżki wobec rzeczywistego adresu serwera
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Otwiera uporządkowany szybki strumień; po przesłaniu natychmiast zamyka kierunek zapisu z FIN
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Otrzymano {} bajtów", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Pełny kod: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` i `LocalSlabPool`

`SlabPage` to strona ponownie używalna z lokalnego w wątku arena; `SLAB_CAP` wynosi 2 KiB. Implementuje `mpath_link::OwnedBuf` i używa kursora nagłówka do rejestracji zarezerwowanego miejsca:

- `clear` / `copy_from` / `try_copy_from`: nadpisywanie zawartości na tej samej pamięci.
- `reserve_head` / `advance` / `unadvance`: dodawanie i usuwanie nagłówka w miejscu na łańcuchu, bez przemieszczania obciążenia.
- `prepare_for_rx` / `prepare_len`: przygotowanie długości i zakresu zapisywalnego przed przyjęciem.

`LocalSlabPool::new(prealloc)` wstępnie alokuje arenę, `take` pobiera domyślną stronę, `take_for(cap)` pobiera najmniejszą stronę mogącą pomieścić `cap`, `SlabPage` przy `Drop` natychmiast zwraca się do puli, a `trim_idle_rss` w czasie bezczynności zwraca strony fizyczne systemowi.

### Nośniki UDP i TCP

`HioUdpLink` encapsuluje dostrojony socket UDP i implementuje `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: pojedynczy socket lub sekwencyjna pula portów.
- `bind_reuse_port`: współdzielenie tego samego portu przez wielordzeniowe workery, z dystrybucją per strumień przez jądro.
- Przy konstrukcji wykrywa GSO i Linux `UDP_GRO`; `with_mtu` nadpisuje zgłoszony MTU ścieżki.
- `set_ttl` ustawia TTL IPv4 lub liczbę skoków IPv6; `set_ecn` przełącza oznaczenie ECN ruchu wyjściowego.

`TcpLink` zapewnia niezawodny strumień z podziałem na ramki w formacie `[u16_be długość | dane]`, deklarując `LinkCaps::RELIABLE_STREAM` i wykorzystując 2-bajtowy nagłówek rezerwowy oraz bufor `BytesMut` z zerowym kopiowaniem do obsługi wysyłania i odbierania ramek (dostępna jest również funkcja `recv_frame_bytes_mut`, która bezpośrednio wycina kontrolowane ramki typu `BytesMut`). `connect` inicjuje połączenie, natomiast `connect_reuse` i `sim_open_reuse` umożliwiają jednoczesne otwieranie połączeń TCP; `TcpListener::bind` oraz `accept` służą do przyjmowania połączeń. `TcpError` i `TcpResult` zbierają informacje o błędach.

### `HioMpConn` i `HioMpListener`

`HioMpConn` to uchwyt połączenia pojedynczej sesji; podłożony reaktor działa do zamknięcia:

- `connect(link_li, peer_addr_li, cfg)`: dialowanie po stronie klienta; ścieżki są tworzone parami wg `(link, peer_addr)`.
- `listen(link_li, cfg)`: po stronie serwera tworzy sesję na już związanym łańcuchu.
- `from_punched(role, path_li, cfg)`: bezpośrednio używa `PunchedPath` uzyskanego przez punch, zachowując relację jeden do jednego między lokalną a zdalną.
- `handle()`: pobiera `&MpShardHandle` dla workerów wielordzeniowych.
- `local_addr_li()`: adres wiązania niższego łańcucha.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: gorące dodawanie ścieżek do działającej sesji.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulacja bajtów ack / RX per ścieżka.
- `telemetry()`: uchwyt odczytu telemetrii bez trzymania.
- `into_handle()`: konsumuje uchwyt, przejmując `MpShardHandle` w celu przeniesienia między wątkami.

`HioMpListener::plan(addr, port_cnt, cfg)` tylko rejestruje plan wiązania; `accept` wiąże porty w runtime hio i zwraca serwerowy `HioMpConn<HioUdpLink>`; `plan_addr_li` pozwala na ponowne użycie zadanego adresu.

### Współdzielony uchwyt sesji `MpSessionHandle`

Zarówno `HioMpConn`, jak i `MuxSessionHandle` przez `Deref` współdzielą `MpSessionHandle` — metody strumieni, datagramów, handshake'u i statystyk są implementowane tylko raz:

- `open_stream` / `send` / `recv`: strumień wiarygodny.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagramy niewiarygodne.
- `close`: eleganckie zamknięcie.
- `wait_established` / `is_established`: oczekiwanie na lub sprawdzenie zakończenia handshake'u.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statystyki i zrzut ścieżki.
- `handle()`: pobiera `MpShardHandle`.

### `MpShardHandle`

Ograniczony uchwyt między współwtyczkami wielordzeniowymi a reaktorem; obsługuje `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, odbiór i wysyłkę datagramów oraz `close`. Zapobiega wynoszeniu stanu sesji `Rc<RefCell<_>>` z wątku reaktora.

### `HioMpMux` i `MuxSessionHandle`

`HioMpMux` współdzieli wspólny port UDP i jeden port nasłuchujący TCP według zaciemnionego ID sesji:

- `new(udp_li, tcp_listener_li)`: uruchamia jednowątkowy multiplexer.
- `register(key, cfg)`: rejestruje sesję z `ObfsKey`, zwraca `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: dołącza nośnik roamingu lub rezerwy do istniejącej sesji.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: zapytania strony administracyjnej.
- `send_punch`: wysyła zaciemniony pakiet sondujący punch z wspólnego socketu UDP.
- `dial_mux_tcp`: dialuje do wspólnego portu TCP nasłuchującego po stronie drugiej i kończy uwierzytelnienie.

`MuxSessionHandle` to uchwyt pojedynczej sesji zarejestrowanej w `HioMpMux`:

- `session_id()`: numer zarejestrowanej sesji.
- `path_cnt()`: bieżąca liczba ścieżek zarejestrowanych przez multiplexer.
- Pozostałe metody strumieni, datagramów, handshake'u i statystyk współdzielą `MpSessionHandle` przez `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` i `tcp_rx_cap` podają rekomendowaną konfigurację po stronie serwera.

### Host punch

`HioPunchHost` implementuje `PunchHost` z [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), dostarczając wiązanie UDP, pulę portów, jednoczesne otwarcie TCP, sen i zegar, dzięki czemu strategie punch działają bezpośrednio na rzeczywistych socketach.

`ObfsPunchHost::new(key, dir_client)` nadkłada warstwę [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), sprawiając, że wszystkie strategie punch transparentnie działają na zaciemnionym łańcuchu; `new_aead256` używa kierunkowego klucza AES-256-GCM.

### Powiązane crate

- [hio](https://atomgit.com/net3/hio): niższa warstwa asynchronicznego runtime'u w modelu opartym na ukończeniu i socketów.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): maszyna stanów protokołu multipath.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakcja łańcucha i trait buforowania.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): zaciemnianie i opakowanie AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategie punch i koordynacja.

## Szczegóły oceny wydajności

${ ./bench/detail.md }
