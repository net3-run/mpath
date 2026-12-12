# Wykrywanie publicznych adresów w obu stosach oraz topologii sieci

`mpath-pubip` zapewnia asynchroniczne wykrywanie publicznych adresów IPv4 / IPv6 w obu stosach do przebijania NAT w trybie wielodrogowym, klasyfikację zachowań wieloźródłowego STUN, zimne uruchamianie BitTorrent IPv6 Mainline DHT oraz międzyplatformowe nasłuchiwanie ponownego łączenia po przerwaniu połączenia.

Rozdziela on publiczne adresy fizycznych interfejsów sieciowych, wirtualne adresy sieci nakładkowych oraz prywatne adresy sieci lokalnej: wykrywanie adresów publicznych jest podejmowane przez dostawców z różnych ASN na podstawie konsensusu większościowego, co zapobiega fałszowaniu danych przez pojedynczy węzeł; sieć nakładkowa automatycznie rozpoznaje Tailscale / WireGuard / ZeroTier i wyklucza `docker`, `clash` oraz `198.18.0.0/15`.

## Użycie i interfejsy

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Uruchomienie usługi nasłuchującej w tle zmian adresów publicznych oraz stanu sieci systemu
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Oczekiwanie na osiągnięcie konsensusu większościowego przez pierwsze wykrycie STUN w obu stosach oraz BT DHT
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

Służba wykrywająca w obu stosach i utrzymująca połączenie, działająca w pętli zdarzeń `hio`:

- Wykrywanie IPv4 i IPv6 odbywa się równolegle; niedostępność jednego stosu nie blokuje drugiego;
- Mechanizm wyścigu z amortyzacją oparty na EWMA RTT i wykładniczym czasie chłodzenia, z głosowaniem pogrupowanym według dostawców (`ConsensusTally`);
- Integracja z `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` oraz międzyplatformowe przełączanie na odpytywanie); zmiany interfejsu sieciowego lub routingu wyzwalają odświeżenie po upływie okna de-bouncingu.

### `DhtProber` i zimne uruchamianie z obrazów lustrzanych

Za pośrednictwem [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) priorytetowo odpytywane są rekordy AAAA węzłów korzeniowych BitTorrent w serwerach DoH, takich jak Alibaba i Tencent, a następnie wysyłane są żądania BEP 32 / BEP 42 z `"want": ["n4", "n6"]`. W razie potrzeby pobierane są oficjalne pliki `.torrent` dystrybucji Ubuntu z obrazów lustrzanych TUNA (Uniwersytet Tsinghua) i Uniwersytetu Naukowo-Technologicznego w Chinach, a następnie, za pomocą trackerów IPv6 i komunikatów BT `PORT`, zimno uruchamiana jest lokalna sieć DHT o niskim opóźnieniu.

### Odczyt migawek i kopiowanie między rdzeniami

`current` zapewnia lokalny dla wątku odczyt najnowszej migawki bez alokacji pamięci.

`replica_channel()` tworzy kanał SPSC; `add_replica_tx(tx)` przypisuje nadawcę do usługi i natychmiast przesyła kopię bieżącej migawki. `spawn_replica_listener(rx)` uruchamia na rdzeniu roboczym lustrzany nasłuchiwacz, umożliwiając współdzielenie publicznych punktów końcowych bez użycia blokad wzajemnego wykluczenia ani zmiennych atomowych.

`trigger_refresh()` żąda natychmiastowego uruchomienia wykrycia w tle.

## Przełączniki funkcjonalności

Domyślnie nie włączane są wymagające zależności, dzięki czemu `bbb` oraz rdzeniowy `msync` zachowują niewielki rozmiar bez TLS:

- `doh`: parsowanie DoH zgodnie z RFC 8484, wprowadzające [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) oraz stos TLS/żądań z `hio`;
- `dht`: kodowanie i dekodowanie BitTorrent Mainline DHT; w połączeniu z `doh` umożliwia wykrywanie online;
- `mirror`: zimne uruchamianie z obrazów lustrzanych IPv6 DHT, domyślnie włączające `doh` i `dht`;
- `netmon`: natywne nasłuchiwanie zdarzeń sieciowych w Linux `AF_NETLINK` / macOS `PF_ROUTE`; w przypadku braku włączenia przełączanie się na odpytywanie;
- `full`: wszystkie powyższe funkcje.

Refleksja STUN, skanowanie lokalnych kart sieciowych, głosowanie konsensusowe oraz typy konfiguracji są zawsze dostępne.
