# Symulator sieci deterministycznej i NAT

`mpath-sim` umożliwia uruchomienie protokołów wielodrogowych w czystej pamięci: wirtualny zegar napędza dyskretne zdarzenia, bramka NAT o 9 stanach decyduje o mapowaniu i filtrowaniu, a łącza zgodnie z konfiguracją wprowadzają opóźnienia, utratę pakietów i ograniczenia przepustowości — ten sam kod w ciągu milisekund odtwarza minutowe scenariusze WAN, a wyniki są w pełni powtarzalne.

Nie jest powiązany z rzeczywistymi kartami sieciowymi ani nie zależy od asynchronicznego środowiska wykonawczego; poprzez `SimWorld` udostępnia węzły, gniazda, łącza i hosty otwierania tuneli, umożliwiając bezpośrednie sterowanie nimi w testach jednostkowych i regresyjnych.

## Użycie i interfejs

```rust
//! Demonstruje wykonanie handshake'u i przesłanie strumienia w deterministycznej sieci wirtualnej.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Stałe ziarno zapewnia pełną powtarzalność utraty pakietów, jittera i sekwencji czasowych
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Przywiąż wirtualny socket i pobierz publiczny adres serwera
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Przesuwaj czas wirtualny o 2 ms za każdym razem, aż obie strony ukończą handshake
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Wyślij strumień i odczytaj go po drugiej stronie, na końcu zakończ pakietem FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Czas wirtualny {:?}, odebrano {} bajtów", world.elapsed(), got.len());
  Ok(())
}
```

Pełny kod znajduje się w [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` tworzy klonowalny uchwyt świata; identyczne ziarno i sekwencja operacji dają ten sam wynik.

- `add_node` / `add_node_with_nat`: dodaje węzeł wraz z zachowaniem NAT i zwraca identyfikator węzła.
- `bind_socket` / `bind_socket_with_mtu`: wiąże wirtualne gniazdo UDP lub TCP z węzłem.
- `node_pub_addr`: pobiera publiczny adres węzła po odwzorowaniu przez NAT.
- `set_node_profile` / `set_socket_profile`: zastępuje parametry łącza.
- `set_blackout` / `set_socket_blackout`: symuluje przerwanie łącza.
- `rebind_nat`: wymusza na węźle zmianę publicznego adresu IP, pokrywając scenariusze roamingu.
- `node_stat`: odczytuje skumulowane liczniki wysyłki i odbioru, utraconych pakietów oraz oznaczeń ECN.
- `now` / `elapsed` / `advance_by` / `step`: przesuwa wirtualny czas.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: przechwytywanie pakietów i śledzenie nagłówków pakietów.

### `LinkProfile`

Opisuje cechy fizyczne i operatorskie jednokierunkowego łącza; wartości domyślne odpowiadają czystemu łączu o opóźnieniu 20 ms:

- `prop_delay`, `jitter`: opóźnienie propagacji i jednostajny dżitter.
- `bw_bps`, `queue_byte_cap`: przepustowość wąskiego gardła DropTail i górna granica kolejki.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: jednoprzepustowy lub dwuprzepustowy kubełek z żetonami; może odrzucać pakiety lub oznaczać ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: niezależna utrata pakietów i utrata w nagłych okresach modelu Gilberta-Elliotta.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: nieuporządkowanie i szczyty opóźnień o ciężkim ogonie.
- `ack_compress_span`: łączy małe potwierdzenia ACK.
- `blackout`, `block_udp`, `mtu`: przerwanie łącza, blokowanie wyłącznie UDP i czarna dziura MTU ścieżki.
- `codel_target`, `codel_interval`, `codel_ecn`: aktywne zarządzanie kolejką CoDel.
- `tcp_rto`: czas oczekiwania na ponowne wysłanie segmentu po jego utracie w niezawodnym nośniku TCP.

`SimLinkStat` gromadzi liczbę wysłanych i odebranych bajtów oraz pakietów w każdym kierunku, a także przyczyny utraty pakietów (losowe, kolejka, kubełek z żetonami, NAT, MTU, CoDel, czarna dziura), oznaczenia ECN i licznik ponowień TCP.

### `SimNat`

`SimNat` to bramka o rzeczywistym stanie, kierująca ruchem zgodnie z `NatType`: dla NAT stożkowego utrzymuje odwzorowania niezależne od punktu końcowego, dla NAT symetrycznego przydziela porty na podstawie krotki celu, a także wdraża filtrowanie przychodzące niezależne od punktu końcowego, zależne od adresu i zależne od portu. `with_port_range` pozwala zawęzić lub poszerzyć przestrzeń portów odwzorowań, co umożliwia tworzenie scenariuszy o sztywnej symetrii.

### Sterowanie sesjami

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: przesuwa w czasie wysyłanie, odbieranie i timery dla pary sesji.
- `drive_flow_li(world, flow_li, step)`: równolegle przesuwa w czasie wiele grup `SimFlow`, które współdzielą ten sam węzeł będący wąskim gardłem.
- `run_pair(world, future_a, future_b, max_sim_dur)`: równolegle odpytuje dwa obiekty future w wirtualnym czasie; nadaje się do asynchronicznych procesów, takich jak otwieranie tuneli.

### Otwieranie tuneli i przekaźniki

`world.host(node_id)` zwraca `SimPunchHost` implementujący `mpath_punch::PunchHost`, co pozwala uruchomić rzeczywiste strategie otwierania tuneli na symulowanych węzłach. `SimControlPair::new(world, ep_a, ep_b, one_way)` tworzy parę kanałów kontrolnych z opóźnieniem propagacji, implementując jednocześnie `ControlChannel` i `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` dodaje do dowolnego łącza 4-bajtowy nagłówek `ChannelData`, wielokrotnie wykorzystując przepustowość przekaźnika według kanału; `RelayQueue::push_drop_oldest` i `PushOutcome` zapewniają ograniczoną kolejkę i strategię odrzucania, a `ChannelDataHdr` odpowiada za kodowanie i dekodowanie nagłówka.

### Przechwytywanie pakietów i ślady

`PcapWriter` zapisuje dane w formacie libpcap, co ułatwia analizę w Wiresharku; `SimPacketTrace` rejestruje dla każdego wysłanego komunikatu węzeł, typ pakietu, numer porządkowy i długość, służy do weryfikacji narzutu i proporcji FEC.

### Powiązane crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): sesja sans-I/O poddana testom.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakcja łącza i bufora.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): definicje typów NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): uruchamianie strategii przebicia na symulowanym hoście.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): implementacja tej samej sesji w rzeczywistym środowisku uruchomieniowym.
